use super::*;
use gpui_component::Disableable;
use openless_core::shared_types::BackupChannel;
use serde_json::json;
use std::time::Instant;

pub(super) struct Channel {
    pub value: ChannelSummary,
    model: String,
}
pub(super) async fn load(core: &OpenLessBackend, kind: Kind) -> anyhow::Result<Vec<Channel>> {
    let rows = core.list_channels(kind).await?;
    let account = if kind == Kind::Asr {
        openless_core::credentials::ASR_MODEL_ACCOUNT
    } else {
        openless_core::credentials::LLM_MODEL_ACCOUNT
    };
    let mut result = Vec::with_capacity(rows.len());
    for value in rows {
        let model = read(core, Some(&value.id), account)
            .await
            .ok()
            .flatten()
            .map(SecretValue::into_exposed)
            .unwrap_or_default();
        result.push(Channel { value, model })
    }
    Ok(result)
}
#[derive(Clone)]
struct Drag {
    kind: Kind,
    id: String,
    name: SharedString,
    p: Palette,
}
impl Render for Drag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        row()
            .rounded(radius::md())
            .shadow_lg()
            .bg(self.p.bg)
            .px(dp(16.))
            .py(dp(12.))
            .gap(dp(8.))
            .child(icon("chevLR", 15., self.p.muted))
            .child(label(self.name.clone(), 14., self.p.ink))
    }
}

pub(super) fn local(id: &str) -> bool {
    matches!(
        id,
        "foundry-local-whisper"
            | "sherpa-onnx-local"
            | "local-qwen3"
            | "local-qwen3-mlx"
            | "local-qwen3-c"
            | "local-whisper"
    )
}
pub(super) fn verifiable(kind: Kind, id: &str) -> bool {
    !retired(id)
        && !id.starts_with("experimental-")
        && (local(id)
            || descriptor(provider(kind), id)
                .is_some_and(|v| v.validation_probe != openless_core::ValidationProbe::Unsupported))
}

impl Workspace {
    pub(super) fn channel_name(&self, kind: Kind, value: &ChannelSummary) -> SharedString {
        if value.name.trim().is_empty() {
            self.provider_label(provider(kind), &value.provider_type)
        } else {
            value.name.trim().to_owned().into()
        }
    }
    fn move_channel(&mut self, kind: Kind, from: &str, to: &str, cx: &mut Context<Self>) {
        let state = &mut self.settings.services;
        if from == to || state.mutating || state.collapsing.is_some() {
            return;
        }
        let list = state.directory.rows_mut(kind);
        let Some(a) = list.iter().position(|v| v.value.id == from) else {
            return;
        };
        let Some(b) = list.iter().position(|v| v.value.id == to) else {
            return;
        };
        if list[a].value.enabled != list[b].value.enabled
            || retired(&list[a].value.provider_type)
            || retired(&list[b].value.provider_type)
        {
            return;
        }
        let item = list.remove(a);
        list.insert(b, item);
        let ids = list.iter().map(|v| v.value.id.clone()).collect();
        state.mutating = true;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move { Ok(core.reorder_channels(kind, ids).await?) },
            |s, result, cx| s.channel_changed(result, cx),
        );
        cx.notify()
    }
    fn channel_changed(&mut self, result: anyhow::Result<()>, cx: &mut Context<Self>) {
        self.settings.services.mutating = false;
        if let Err(e) = result {
            self.toast(e.to_string(), true, cx)
        }
        self.refresh_channels(cx);
    }
    fn toggle_channel(&mut self, kind: Kind, id: String, enabled: bool, cx: &mut Context<Self>) {
        let state = &mut self.settings.services;
        if state.mutating || state.collapsing.is_some() {
            return;
        }
        let list = state.directory.rows_mut(kind);
        let Some(row) = list.iter_mut().find(|v| v.value.id == id) else {
            return;
        };
        if retired(&row.value.provider_type) {
            return;
        }
        row.value.enabled = enabled;
        state.mutating = true;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move { Ok(core.set_channel_enabled(kind, id, enabled).await?) },
            |s, result, cx| s.channel_changed(result, cx),
        );
        cx.notify()
    }
    pub(super) fn check_channel(
        &mut self,
        kind: Kind,
        id: String,
        provider_id: String,
        cx: &mut Context<Self>,
    ) {
        if !verifiable(kind, &provider_id)
            || !self.settings.services.verifying.insert((kind, id.clone()))
        {
            return;
        }
        let core = self.desktop.core.clone();
        let request = ProviderRequest {
            kind: provider(kind),
            channel_id: Some(id.clone()),
            thinking_enabled: self.prefs.llm_thinking_enabled,
        };
        let channel = id.clone();
        let state = &mut self.settings.services;
        let generation = state.generation;
        let editing = state.editor.as_mut().is_some_and(|editor| {
            if editor.scope.kind() != Some(kind)
                || editor.scope.id() != Some(id.as_str())
                || editor.scope.provider_id() != provider_id
            {
                return false;
            }
            editor.test_result = None;
            editor.pending = true;
            editor.activity = Some(editor::Activity::Test);
            true
        });
        self.work(
            cx,
            async move {
                let started = Instant::now();
                let result = if kind == Kind::Asr && local(&provider_id) {
                    core.services()
                        .local_asr
                        .test_channel(channel.clone())
                        .await
                        .map(|_| true)
                } else {
                    core.services()
                        .provider
                        .validate(request)
                        .await
                        .map(|value| value.ok)
                };
                let elapsed = started.elapsed().as_millis().min(u32::MAX as u128) as u32;
                let (ok, code, failure) = match result {
                    Ok(true) => (true, None, None),
                    Ok(false) => (false, Some("validateFailed".to_owned()), None),
                    Err(error) => (
                        false,
                        Some(crate::error_map::channel_test_error_code(&error)),
                        Some(error),
                    ),
                };
                let same = core
                    .list_channels(kind)
                    .await?
                    .iter()
                    .any(|v| v.id == channel && v.provider_type == provider_id);
                if same {
                    core.record_channel_test(
                        kind,
                        channel,
                        ok,
                        ok.then_some(elapsed),
                        code.clone(),
                    )
                    .await?;
                }
                Ok((same, code, failure))
            },
            move |s, result, cx| {
                s.settings.services.verifying.remove(&(kind, id.clone()));
                let advanced =
                    matches!(&result, Ok((true, Some(code), _)) if editor::advanced_failure(code));
                let notice = match result {
                    Ok((false, _, _)) => (s.t("settings.channels.errChannelMissing"), true),
                    Ok((true, None, _)) => (
                        s.t(if kind == Kind::Asr {
                            "settings.providers.validateSuccessAudio"
                        } else {
                            "settings.providers.validateSuccess"
                        }),
                        false,
                    ),
                    Ok((true, Some(_), Some(err))) => {
                        (crate::error_map::format_provider_error(&s.lang, &err), true)
                    }
                    Ok((true, Some(code), None)) => (
                        crate::error_map::format_channel_test_hint(&s.lang, &code),
                        true,
                    ),
                    Err(_) => (s.t("common.operationFailed"), true),
                };
                let state = &mut s.settings.services;
                if editing
                    && state.generation == generation
                    && let Some(editor) = &mut state.editor
                    && editor.scope.id() == Some(id.as_str())
                    && editor.scope.kind() == Some(kind)
                {
                    editor.pending = false;
                    editor.activity = None;
                    editor.advanced |= advanced;
                    editor.test_result = Some(notice);
                } else if !editing {
                    s.toast(notice.0, notice.1, cx);
                }
                s.refresh_channels(cx);
            },
        );
        cx.notify()
    }
    fn channel_time(&self, at: i64) -> SharedString {
        let age = jiff::Timestamp::now().as_second().saturating_sub(at).max(0);
        match age {
            0..60 => self.t("settings.channels.justNow"),
            60..3600 => self.lang.count("settings.channels.minutesAgo", age / 60),
            3600..86400 => self.lang.count("settings.channels.hoursAgo", age / 3600),
            _ => self.lang.count("settings.channels.daysAgo", age / 86400),
        }
    }
    fn backup_channels(&self, kind: Kind, active: Option<&str>, cx: &Context<Self>) -> Option<Div> {
        let p = self.p;
        let rows = self.settings.services.directory.rows(kind);
        let supported = |v: &Channel| {
            v.value.enabled
                && !retired(&v.value.provider_type)
                && descriptor(provider(kind), &v.value.provider_type).is_some_and(|d| {
                    kind == Kind::Llm
                        || d.auth_requirement != AuthRequirement::None
                        // On-device engines back up the cloud and vice versa.
                        || openless_core::is_local_backup_asr(&v.value.provider_type)
                })
        };
        let first = rows.iter().find(|v| Some(v.value.id.as_str()) == active)?;
        if !supported(first) || first.value.provider_type == "lmstudio" {
            return None;
        }
        let approved = if kind == Kind::Llm {
            &self.prefs.llm_failover_channels
        } else {
            &self.prefs.asr_failover_channels
        };
        let mut count = 0;
        let mut items = vec![];
        for (i, channel) in rows.iter().enumerate() {
            if !supported(channel) || first.value.id == channel.value.id {
                continue;
            }
            let value = &channel.value;
            let id = value.id.clone();
            let ty = value.provider_type.clone();
            let checked = approved.iter().any(|v| v.id == id && v.provider_type == ty);
            if checked {
                count += 1;
            }
            let name = self.channel_name(kind, value);
            let switch = self.switch_control(
                ("backup", i),
                name.clone(),
                checked,
                cx,
                move |s, enabled, _, cx| {
                    let (key, mut next) = if kind == Kind::Llm {
                        (
                            "/llmFailoverChannels",
                            s.prefs.llm_failover_channels.clone(),
                        )
                    } else {
                        (
                            "/asrFailoverChannels",
                            s.prefs.asr_failover_channels.clone(),
                        )
                    };
                    next.retain(|v| v.id != id);
                    if enabled {
                        next.push(BackupChannel {
                            id: id.clone(),
                            provider_type: ty.clone(),
                        })
                    }
                    s.edit(key, json!(next), cx);
                },
            );
            items.push(
                row()
                    .gap(dp(12.))
                    .px(dp(8.))
                    .min_h(dp(36.))
                    .child(
                        p.truncated(
                            format!("{}. {name}", i + 1),
                            13.,
                            FontWeight::NORMAL,
                            p.text,
                        )
                        .flex_1(),
                    )
                    .child(switch),
            );
        }
        if items.is_empty() {
            return None;
        }
        let expanded = self.settings.services.failover;
        let title = self.lang.fmt(
            "settings.channels.failoverTitle",
            &[("n", count.to_string())],
        );
        Some(
            col()
                .child(
                    p.control("backups")
                        .disclosure(title.clone(), expanded)
                        .justify_start()
                        .h(dp(30.))
                        .px(dp(8.))
                        .child(crate::motion::chevron(
                            "backups-chev",
                            "chevRight",
                            13.,
                            p.muted,
                            expanded,
                            0.25,
                        ))
                        .child(title)
                        .on_press(self.click(cx, |s, _, cx| {
                            s.settings.services.failover = !s.settings.services.failover;
                            cx.notify()
                        })),
                )
                .child(crate::motion::Disclosure {
                    id: "failover".into(),
                    body: expanded.then(|| {
                        col()
                            .w_full()
                            .pt(dp(6.))
                            .gap(dp(6.))
                            .child(
                                paragraph(
                                    self.t(if kind == Kind::Llm {
                                        "settings.channels.failoverLlm"
                                    } else {
                                        "settings.channels.failoverAsr"
                                    }),
                                    12.,
                                    p.muted,
                                )
                                .px(dp(9.)),
                            )
                            .children(items)
                    }),
                }),
        )
    }
    pub(super) fn channel_list(&self, kind: Kind, cx: &Context<Self>) -> Div {
        let state = &self.settings.services;
        let p = self.p;
        let rows = state.directory.rows(kind);
        let active = state.directory.active_id(kind);
        let key = if kind == Kind::Llm {
            "settings.channels.llmTitle"
        } else {
            "settings.channels.asrTitle"
        };
        let add =
            move |s: &mut Self, _: &mut Window, cx: &mut Context<Self>| s.new_channel(kind, cx);
        let top = row()
            .gap(dp(9.))
            .child(
                col()
                    .gap(dp(4.))
                    .flex_1()
                    .child(label(self.t(key), 16., p.ink).font_weight(FontWeight::SEMIBOLD))
                    .child(paragraph(
                        self.t("settings.channels.orderHint"),
                        12.,
                        p.muted,
                    )),
            )
            .child(
                p.primary("new-channel", self.t("settings.channels.add"))
                    .on_press(self.click(cx, add)),
            );
        let mut card = self.group_card("").child(top);
        if !state.loaded {
            let skel_rows =
                crate::skeleton::fill_rows((self.size.height - 380.).clamp(160., 340.), 81., 2, 5);
            return card.child(div().pt(dp(13.)).child(crate::skeleton::list_rows_sized(
                "channels-skel",
                p,
                skel_rows,
                68.,
                13.,
                true,
            )));
        }
        if let Some(message) = &state.problem {
            return card.child(div().pt(dp(13.)).child(self.empty_failed(
                "channels-failed",
                EmptySize::Card,
                ErrorScope::Channels,
                message,
                false,
                self.click(cx, |s, _, cx| s.refresh_channels(cx)),
            )));
        }
        if rows.is_empty() {
            return card.child(
                div().pt(dp(13.)).child(
                    self.empty_state(
                        "channels-empty",
                        EmptySize::Card,
                        EmptyKind::FirstUse,
                        self.t("emptyStates.firstUse.channelsTitle"),
                    )
                    .icon("layers")
                    .primary(EmptyAction::new(
                        "create",
                        self.t("emptyStates.firstUse.channelsAdd"),
                        self.click(cx, add),
                    )),
                ),
            );
        }
        let compact = self.prefs.stacked_row_layout || self.size.width < 890.;
        for (i, row_data) in rows.iter().enumerate() {
            let value = &row_data.value;
            let name = self.channel_name(kind, value);
            let id = value.id.clone();
            let ty = value.provider_type.clone();
            let slug = self.provider_label(provider(kind), &ty);
            let old = retired(&ty);
            let selected = active == Some(&id);
            let testing = state.verifying.contains(&(kind, id.clone()));
            let can_test = verifiable(kind, &ty);
            let model = if row_data.model.is_empty() {
                self.t(if local(&ty) {
                    "settings.channels.localModelManaged"
                } else {
                    "settings.channels.modelNotSet"
                })
            } else {
                row_data.model.clone().into()
            };
            let title = row()
                .min_w_0()
                .gap(dp(7.))
                .child(p.truncated(name.clone(), 14., FontWeight::SEMIBOLD, p.ink))
                .when(selected, |d| {
                    d.child(
                        p.badge(self.t("settings.channels.current"))
                            .bg(p.subtle)
                            .text_color(p.blue),
                    )
                })
                .when(old, |d| {
                    d.child(p.badge(self.t("experimentalAsr.retiredLabel")))
                });
            let last_test = value.last_test.as_ref().map(|info| {
                let (result, hint) = if info.ok {
                    (self.t("settings.channels.passed"), None)
                } else if let Some(err) = info.error.as_deref().filter(|s| !s.trim().is_empty()) {
                    let short = crate::error_map::format_channel_test_error(&self.lang, err);
                    let full = crate::error_map::format_channel_test_hint(&self.lang, err);
                    (
                        self.lang
                            .fmt("settings.channels.failed", &[("reason", short.to_string())]),
                        Some(full),
                    )
                } else {
                    (self.t("settings.channels.failedPlain"), None)
                };
                let ms = info
                    .latency_ms
                    .map(|n| format!(" · {n}\u{00A0}ms"))
                    .unwrap_or_default();
                let when = self.channel_time(info.at);
                let stale = jiff::Timestamp::now().as_second().saturating_sub(info.at) > 86400;
                div().pt(dp(4.)).child(
                    div()
                        .id(SharedString::from(format!("channel-last-test-{id}")))
                        .child(p.numeric(
                            format!("{result}{ms} · {when}"),
                            11.,
                            if stale {
                                p.muted
                            } else if info.ok {
                                p.green
                            } else {
                                p.red
                            },
                        ))
                        .when_some(hint, |d, text| d.hover_label(text)),
                )
            });
            let description = col()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(title)
                .child(div().pt(dp(4.)).min_w_0().child(
                    crate::ui::SemanticText::model(format!("{slug} · {model}")).label(
                        p,
                        12.,
                        FontWeight::NORMAL,
                        p.muted,
                    ),
                ))
                .child(crate::motion::Disclosure {
                    id: SharedString::from(format!("channel-test-{id}")).into(),
                    body: last_test,
                });
            let action_group: SharedString = format!("channel-actions-{id}").into();
            let mut tools = row().gap(dp(5.));
            let prev = i.checked_sub(1).and_then(|i| rows.get(i));
            let next = rows.get(i + 1);
            for (up, neighbor) in [(true, prev), (false, next)] {
                let target = neighbor.filter(|c| {
                    c.value.enabled == value.enabled && !old && !retired(&c.value.provider_type)
                });
                let tool = p.tool_in(
                    (if up { "up" } else { "down" }, i),
                    if up { "up" } else { "down" },
                    self.t(if up {
                        "uiRefinement.moveUp"
                    } else {
                        "uiRefinement.moveDown"
                    }),
                    action_group.clone(),
                    Placement::Top,
                );
                tools = tools.child(if let Some(other) = target {
                    let id = id.clone();
                    let to = other.value.id.clone();
                    tool.on_press(
                        self.click(cx, move |s, _, cx| s.move_channel(kind, &id, &to, cx)),
                    )
                } else {
                    tool.opacity(0.28).cursor_default()
                });
            }
            let test_id = id.clone();
            let edit = value.clone();
            let enable = id.clone();
            let sortable = !old
                && !state.mutating
                && state.collapsing.is_none()
                && [prev, next].into_iter().flatten().any(|neighbor| {
                    neighbor.value.enabled == value.enabled
                        && !retired(&neighbor.value.provider_type)
                });
            let mut handle = row()
                .id(("handle", i))
                .min_w(dp(35.))
                .h(dp(30.))
                .gap(dp(2.))
                .flex_shrink_0()
                .rounded(radius::md())
                .justify_center()
                .when(sortable, |d| d.child(icon("grip", 13., p.muted)))
                .child(p.numeric((i + 1).to_string(), 13., p.muted));
            if sortable {
                let ghost = Drag {
                    kind,
                    id: id.clone(),
                    name: name.clone(),
                    p,
                };
                let hint = self.t("uiRefinement.reorderHint");
                handle = handle
                    .cursor_grab()
                    .hover(move |style| style.bg(p.hover))
                    .hover_label(hint)
                    .on_drag(ghost, |item, _, _, cx| cx.new(|_| item.clone()));
            }
            let verify_hint = self.t(if can_test {
                "settings.channels.verifyHint"
            } else {
                "settings.channels.verificationUnavailable"
            });
            let toggle = self
                .switch_control(
                    SharedString::from(format!("enabled-{id}")),
                    name.clone(),
                    value.enabled && !old,
                    cx,
                    move |s, enabled, _, cx| s.toggle_channel(kind, enable.clone(), enabled, cx),
                )
                .disabled(old || state.mutating);
            let verify_label = self.t("settings.channels.verify");
            let verify_name = self.t(if testing {
                "settings.channels.verifying"
            } else {
                "settings.channels.verify"
            });
            let verify = p
                .morph(
                    ("verify-morph", i),
                    p.control(("verify", i))
                        .bg(p.surface)
                        .named(verify_name)
                        .hover_label_in(action_group.clone(), Placement::Top, verify_hint)
                        .when_else(
                            can_test && !testing,
                            |d| {
                                d.on_press(self.click(cx, move |s, _, cx| {
                                    s.check_channel(kind, test_id.clone(), ty.clone(), cx)
                                }))
                            },
                            |d| d.opacity(0.42).cursor_default(),
                        ),
                    verify_label,
                    p.text,
                )
                .busy(testing);
            let edit = p
                .tool_in(
                    ("edit", i),
                    "pencil",
                    self.t("settings.channels.edit"),
                    action_group.clone(),
                    Placement::Top,
                )
                .on_press(self.click(cx, move |s, _, cx| {
                    if !s.settings.services.mutating && s.settings.services.collapsing.is_none() {
                        s.open_channel(kind, edit.clone(), false, cx)
                    }
                }));
            let delete = self.channel_delete_button(kind, value, false, cx);
            let secondary = row().gap(dp(9.)).flex_shrink_0().child(tools).child(verify);
            let primary = row().w_full().gap(dp(8.)).child(handle).child(description);
            let content = if compact {
                col()
                    .gap(dp(6.))
                    .child(primary.child(edit).child(toggle))
                    .child(row().justify_end().child(secondary.child(delete)))
            } else {
                primary
                    .child(secondary)
                    .child(edit)
                    .child(delete)
                    .child(toggle)
            };
            let entry = content
                .id(SharedString::from(format!("channel-{id}")))
                .hover_group(action_group)
                .py(dp(12.))
                .flex_shrink_0()
                .drag_over::<Drag>(move |s, _, _, _| s.bg(p.hover))
                .on_drop(cx.listener(move |s, drag: &Drag, _, cx| {
                    if drag.kind == kind {
                        s.move_channel(kind, &drag.id, &id, cx)
                    }
                }));
            card = card.child(self.channel_collapse(
                kind,
                &value.id,
                col().child(p.divider()).child(entry),
                cx,
            ));
        }
        card.child(crate::motion::Disclosure {
            id: ("channels-backup", kind as usize).into(),
            body: self
                .backup_channels(kind, active, cx)
                .map(|el| col().gap(dp(10.)).child(p.divider()).child(el)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Channel, ChannelSummary, Kind, Services};

    fn item(id: &str) -> Channel {
        Channel {
            value: ChannelSummary {
                id: id.into(),
                name: id.into(),
                provider_type: "gemini".into(),
                enabled: true,
                order: 0,
                last_test: None,
            },
            model: "fixture".into(),
        }
    }

    #[test]
    fn completed_channel_collapse_is_idempotent_and_kind_scoped() {
        let mut state = Services::default();
        state.directory.asr = vec![item("one"), item("two")];
        state.directory.llm = vec![item("two"), item("three")];
        state.collapsing = Some((Kind::Llm, "two".into()));
        state.finish_collapse();
        state.finish_collapse();
        assert!(state.collapsing.is_none());
        assert_eq!(state.directory.llm.len(), 1);
        assert_eq!(state.directory.llm[0].value.id, "three");
        assert_eq!(state.directory.asr.len(), 2);
    }
}
