use super::components::{ButtonSize, ButtonVariant, EmptyStateKind, PillSize, PillTone};
use super::theme::{RADIUS_CARD, RADIUS_CONTROL, RADIUS_PANEL};
use super::{Desktop, Dialog, Page};
use gpui::{Context, Div, FontWeight, PromptButton, PromptLevel, div, prelude::*, px};
use openless_core::{
    ChannelKind, LocalAsrTarget, ProviderKind, provider_rules::provider_descriptors,
    shared_types::PipelineMode,
};

impl Desktop {
    pub(super) fn services(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        let prefs = self.backend.get_preferences();
        let current = openless_core::shared_types::effective_pipeline_mode(
            prefs.multimodal_pipeline_enabled,
            prefs.pipeline_mode,
        );
        let mut mode_track = self.segmented_track().flex_nowrap();
        for (name, mode) in [
            ("pipelineModeTraditional", PipelineMode::Traditional),
            ("pipelineModeMultimodal", PipelineMode::Multimodal),
            ("pipelineModeDeepseek", PipelineMode::Deepseek),
        ] {
            mode_track = mode_track.child(self.segmented_option(
                name,
                self.t(&format!("settings.providers.{name}")),
                None,
                mode == current,
                true,
                cx,
                move |view, _, cx| {
                    view.detail = Some(if mode == PipelineMode::Multimodal {
                        "omni"
                    } else if mode == PipelineMode::Deepseek {
                        "deepseek"
                    } else {
                        "asr"
                    });
                    let backend = view.backend.clone();
                    view.pending_toast = Some(view.t("common.saved"));
                    view.perform(cx, async move {
                        crate::app_service::set_pipeline_mode(&backend, mode).await
                    });
                },
            ));
        }

        let pipeline_section = self
            .settings_section()
            .child(self.setting_row_2col(
                self.t("settings.providers.pipelineModeLabel"),
                self.t_opt("settings.providers.pipelineModeHint").map(Into::into),
                true,
                mode_track,
            ))
            .when_some(
                self.t_opt("settings.providers.pipelineIsolationNotice"),
                |col, notice| {
                    col.child(
                        div()
                            .text_size(px(12.5 * s))
                            .text_color(c.ink_3)
                            .child(notice),
                    )
                },
            );

        let section = if current == PipelineMode::Deepseek {
            "deepseek"
        } else {
            self.detail.unwrap_or(match current {
                PipelineMode::Traditional => "asr",
                PipelineMode::Deepseek => "deepseek",
                PipelineMode::Multimodal => "omni",
            })
        };

        let asr_configured = self
            .data
            .credentials
            .as_ref()
            .is_some_and(|st| st.asr_configured);
        let llm_configured = self
            .data
            .credentials
            .as_ref()
            .is_some_and(|st| st.llm_configured);

        let mut toolbar = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4. * s))
            .border_b_1()
            .border_color(c.line_soft);
        let service_tabs: &[&str] = if cfg!(target_os = "macos") {
            &["asr", "llm", "omni", "connections"]
        } else {
            &["asr", "llm", "omni", "models", "connections"]
        };
        for &key in service_tabs {
            let active = section == key;
            let inactive_for_mode = match current {
                PipelineMode::Traditional => key == "omni",
                PipelineMode::Multimodal => matches!(key, "asr" | "llm"),
                PipelineMode::Deepseek => true,
            };
            let missing_dot = match key {
                "asr" if current == PipelineMode::Traditional => !asr_configured,
                "llm" if current == PipelineMode::Traditional => !llm_configured,
                _ => false,
            };
            toolbar = toolbar.child(
                div()
                    .id(key)
                    .tab_index(0)
                    .relative()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_end()
                    .px(px(10. * s))
                    .pt(px(10. * s))
                    .pb(px(9. * s))
                    .cursor_pointer()
                    .text_size(px(13.5 * s))
                    .whitespace_nowrap()
                    .when(inactive_for_mode && !active, |el| el.opacity(0.55))
                    .when(active, |el| {
                        el.text_color(c.ink)
                            .font_weight(FontWeight::SEMIBOLD)
                            .border_b(px(2.))
                            .border_color(c.ink)
                    })
                    .when(!active, |el| {
                        el.text_color(c.inactive)
                            .font_weight(FontWeight::MEDIUM)
                            .hover(move |st| st.text_color(c.choice_hover_ink))
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5. * s))
                            .child(self.t(&format!("modal.serviceViews.{key}")))
                            .when(missing_dot, |r| {
                                r.child(div().size(px(6. * s)).rounded_full().bg(c.err))
                            }),
                    )
                    .on_click(cx.listener(move |view, _, window, cx| {
                        if key == "models" {
                            view.navigate(Page::Models, window, cx);
                        } else {
                            view.detail = Some(key);
                            cx.notify();
                        }
                    })),
            );
        }

        let mut body = div()
            .w_full()
            .max_w(px(1000. * s))
            .mx_auto()
            .flex()
            .flex_col()
            .gap(px(16. * s))
            .child(pipeline_section)
            .when(current != PipelineMode::Deepseek, |col| col.child(toolbar));
        if section == "deepseek" {
            return body.child(self.deepseek_settings(cx));
        }
        if section == "connections" {
            return body.child(
                self.settings_section()
                    .child(self.section_title(self.t("settings.network.title")))
                    .child(self.setting_row_2col(
                        self.t("settings.network.useSystemProxyLabel"),
                        self.t_opt("settings.network.useSystemProxyDesc").map(Into::into),
                        true,
                        self.ol_switch(
                            "services-use-system-proxy",
                            prefs.use_system_proxy,
                            false,
                            self.pending,
                            cx,
                            |view, next, _, cx| {
                                view.update_setting(cx, move |p| p.use_system_proxy = next);
                            },
                        ),
                    )),
            );
        }
        if section == "omni" {
            let active_omni = if self.data.active_omni.is_empty() {
                prefs.active_omni_provider.as_str()
            } else {
                self.data.active_omni.as_str()
            };
            let mut list = self
                .settings_section()
                .gap(px(8. * s))
                .child(self.section_title(self.t("settings.providers.omniTitle")))
                .child(
                    div()
                        .pb(px(6. * s))
                        .text_size(px(12.5 * s))
                        .text_color(c.ink_3)
                        .child(self.t("settings.providers.omniDesc")),
                );
            for (i, item) in provider_descriptors(ProviderKind::Omni)
                .into_iter()
                .enumerate()
            {
                let id = item.provider_type.as_str().to_owned();
                let selected = active_omni == id;
                let edit = id.clone();
                let test = id.clone();
                list = list.child(
                    div()
                        .w_full()
                        .px(px(14. * s))
                        .py(px(12. * s))
                        .rounded(px(RADIUS_PANEL * s))
                        .bg(if selected {
                            c.blue_soft
                        } else {
                            c.surface_raised
                        })
                        .border_1()
                        .border_color(if selected {
                            c.pill_blue_border
                        } else {
                            gpui::transparent_black()
                        })
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8. * s))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(120. * s))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_size(px(13.5 * s))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(c.ink)
                                .child(self.t(&format!(
                                    "settings.providers.presets.{}",
                                    item.label_key
                                ))),
                        )
                        .when(selected, |r| {
                            r.child(self.pill(
                                self.t("settings.channels.current"),
                                PillTone::Blue,
                                PillSize::Sm,
                            ))
                        })
                        .child(self.ol_button(
                            ("omni-verify", i),
                            self.t("settings.channels.verify"),
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                            cx,
                            move |view, _, cx| {
                                view.validate_provider_card(ProviderKind::Omni, test.clone(), cx);
                            },
                        ))
                        .child(self.ol_icon_button(
                            ("omni-edit", i),
                            "pencil",
                            self.t("settings.channels.edit"),
                            ButtonVariant::Ghost,
                            ButtonSize::Sm,
                            cx,
                            move |view, window, cx| {
                                view.present(
                                    Dialog::Channel(ProviderKind::Omni, edit.clone()),
                                    window,
                                    cx,
                                );
                            },
                        ))
                        .when(!selected, |r| {
                            let descriptor = item.clone();
                            r.child(self.ol_button(
                                ("omni-enable", i),
                                self.t("style.pack.activate"),
                                ButtonVariant::Blue,
                                ButtonSize::Sm,
                                cx,
                                move |view, _, cx| {
                                    let id = id.clone();
                                    let descriptor = descriptor.clone();
                                    let backend = view.backend.clone();
                                    view.pending_toast = Some(view.t("common.saved"));
                                    view.perform(cx, async move {
                                        crate::app_service::switch_omni_provider(
                                            &backend,
                                            id,
                                            &descriptor,
                                        )
                                        .await
                                    });
                                },
                            ))
                        }),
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
        let first_enabled_id = channels
            .iter()
            .find(|ch| ch.enabled)
            .map(|ch| ch.id.as_str());
        let mut list = self.settings_section().gap(px(10. * s)).child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12. * s))
                .pb(px(10. * s))
                .border_b(px(0.5))
                .border_color(c.line)
                .child(
                    div()
                        .text_size(px(13. * s))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.ink_2)
                        .child(self.t(if kind == ChannelKind::Asr {
                            "settings.channels.asrTitle"
                        } else {
                            "settings.channels.llmTitle"
                        })),
                )
                .child(
                    self.row()
                        .gap(px(8. * s))
                        .child(self.import_providers_button(cx))
                        .child(self.ol_button_icon(
                            "new-provider",
                            "plus",
                            self.t("settings.channels.add"),
                            ButtonVariant::Blue,
                            ButtonSize::Sm,
                            cx,
                            move |view, window, cx| {
                                let pkind = if kind == ChannelKind::Llm {
                                    ProviderKind::Llm
                                } else {
                                    ProviderKind::Asr
                                };
                                view.present(Dialog::Channel(pkind, String::new()), window, cx);
                            },
                        )),
                ),
        );
        if channels.is_empty() {
            list = list.child(self.empty_state_row(
                EmptyStateKind::Neutral,
                self.t("settings.channels.empty"),
                None,
            ));
        }
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        for (i, channel) in channels.iter().enumerate() {
            let id = channel.id.clone();
            let edit = id.clone();
            let toggle = id.clone();
            let is_primary = first_enabled_id == Some(channel.id.as_str());
            let enabled = channel.enabled;
            let provider = providers
                .iter()
                .find(|p| p.provider_type.as_str() == channel.provider_type)
                .map(|p| self.t(&format!("settings.providers.presets.{}", p.label_key)))
                .unwrap_or_else(|| channel.provider_type.clone());
            let name = if channel.name.trim().is_empty() {
                provider.clone()
            } else {
                channel.name.clone()
            };
            let configured_model = self.data.channel_models.get(&channel.id).cloned();
            let is_local_asr = kind == ChannelKind::Asr
                && openless_core::dictation_context::is_local_asr_provider(&channel.provider_type);
            let pkind = if kind == ChannelKind::Llm {
                ProviderKind::Llm
            } else {
                ProviderKind::Asr
            };
            // Exact `ChannelList.tsx:500-511` subtitle: avoid duplicating provider name when unnamed.
            let show_provider_prefix = !channel.name.trim().is_empty() && name != provider;
            let model_text = if channel.provider_type == "apple-speech" {
                self.t("settings.providers.appleSpeechLocalNote")
            } else if let Some(model) = configured_model.filter(|m| !m.trim().is_empty()) {
                model
            } else if is_local_asr {
                self.t("settings.channels.localModelManaged")
            } else {
                self.t("settings.channels.modelNotSet")
            };
            let test_unavailable = channel.provider_type == "apple-speech";

            // Exact `ChannelTestResult` (`ChannelList.tsx:628-702` & official video 00:29).
            let mut status_line = self
                .row()
                .flex_wrap()
                .gap(px(6. * s))
                .pt(px(2. * s))
                .text_size(px(12. * s))
                .text_color(c.ink_3)
                .child(self.t(if test_unavailable {
                    "settings.channels.verificationUnavailable"
                } else {
                    "settings.channels.lastCheck"
                }));
            if !test_unavailable {
                if let Some(test) = &channel.last_test {
                    let stale = now_secs - test.at > 86_400 * 7;
                    let result_color = if stale {
                        c.ink_2
                    } else if test.ok {
                        c.ok
                    } else {
                        c.err
                    };
                    let result_label = if test.ok {
                        self.t("settings.channels.passed")
                    } else {
                        let reason = test
                            .error
                            .as_deref()
                            .filter(|e| !e.trim().is_empty())
                            .map(|e| self.localize_provider_error(e));
                        match reason {
                            Some(r) => self
                                .t("settings.channels.failed")
                                .replace("{{reason}}", &r),
                            None => self.t("settings.channels.failedPlain"),
                        }
                    };
                    status_line = status_line.child(
                        div()
                            .text_color(result_color)
                            .child(result_label),
                    );
                    if test.ok
                        && let Some(ms) = test.latency_ms
                    {
                        status_line = status_line.child(
                            self.t("settings.channels.elapsed")
                                .replace("{{ms}}", &ms.to_string()),
                        );
                    }
                    let age = (now_secs - test.at).max(0);
                    let ago = if age < 60 {
                        self.t("settings.channels.justNow")
                    } else if age < 3600 {
                        self.t("settings.channels.minutesAgo")
                            .replace("{{count}}", &(age / 60).to_string())
                    } else if age < 86_400 {
                        self.t("settings.channels.hoursAgo")
                            .replace("{{count}}", &(age / 3600).to_string())
                    } else {
                        self.t("settings.channels.daysAgo")
                            .replace("{{count}}", &(age / 86_400).to_string())
                    };
                    status_line = status_line.child(ago);
                } else {
                    status_line = status_line.child(self.t("settings.channels.notVerified"));
                }
            }

            let mut grip = div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .w(px(20. * s))
                .flex_shrink_0()
                .text_size(px(14. * s))
                .text_color(c.ink_4)
                .child("⠿");
            if channels.len() > 1 {
                let mut reorder_col = div().flex().flex_col().items_center().gap(px(1. * s));
                if i > 0 {
                    let mut ids: Vec<_> = channels.iter().map(|ch| ch.id.clone()).collect();
                    ids.swap(i, i - 1);
                    reorder_col = reorder_col.child(
                        div()
                            .id(("raise", i))
                            .px(px(3. * s))
                            .rounded(px(4. * s))
                            .cursor_pointer()
                            .text_size(px(10. * s))
                            .text_color(c.ink_4)
                            .hover(move |st| st.bg(c.choice_hover_bg).text_color(c.ink))
                            .child("▲")
                            .on_click(cx.listener(move |view, _, _, cx| {
                                let ids = ids.clone();
                                let backend = view.backend.clone();
                                view.perform(cx, async move {
                                    backend.reorder_channels(kind, ids).await?;
                                    Ok(())
                                });
                            })),
                    );
                }
                if i + 1 < channels.len() {
                    let mut ids: Vec<_> = channels.iter().map(|ch| ch.id.clone()).collect();
                    ids.swap(i, i + 1);
                    reorder_col = reorder_col.child(
                        div()
                            .id(("lower", i))
                            .px(px(3. * s))
                            .rounded(px(4. * s))
                            .cursor_pointer()
                            .text_size(px(10. * s))
                            .text_color(c.ink_4)
                            .hover(move |st| st.bg(c.choice_hover_bg).text_color(c.ink))
                            .child("▼")
                            .on_click(cx.listener(move |view, _, _, cx| {
                                let ids = ids.clone();
                                let backend = view.backend.clone();
                                view.perform(cx, async move {
                                    backend.reorder_channels(kind, ids).await?;
                                    Ok(())
                                });
                            })),
                    );
                }
                grip = reorder_col;
            }

            let switch_id = gpui::SharedString::from(format!("enabled:{}", channel.id));
            let enable_pill = div()
                .id(gpui::SharedString::from(format!("enabled-pill:{}", channel.id)))
                .h(px(32. * s))
                .px(px(12. * s))
                .rounded(px(RADIUS_CONTROL * s))
                .bg(c.surface)
                .border_1()
                .border_color(c.line_strong)
                .flex()
                .items_center()
                .gap(px(7. * s))
                .text_size(px(12.5 * s))
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.ink_2)
                .child(self.ol_switch(
                    switch_id,
                    enabled,
                    true,
                    self.pending,
                    cx,
                    move |view, next, _, cx| {
                        let id = toggle.clone();
                        let backend = view.backend.clone();
                        view.pending_toast = Some(view.t("common.saved"));
                        view.perform(cx, async move {
                            backend.set_channel_enabled(kind, id, next).await?;
                            Ok(())
                        });
                    },
                ))
                .child(self.t("settings.channels.enabled"));

            let edit_btn = div()
                .id(("edit", i))
                .tab_index(0)
                .h(px(32. * s))
                .px(px(12. * s))
                .rounded(px(RADIUS_CONTROL * s))
                .bg(c.surface)
                .border_1()
                .border_color(c.line_strong)
                .flex()
                .items_center()
                .gap(px(6. * s))
                .cursor_pointer()
                .text_size(px(12.5 * s))
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.ink_2)
                .hover(move |st| st.bg(c.choice_hover_bg).text_color(c.ink))
                .child(crate::assets::icon("pencil").size(px(13. * s)))
                .child(self.t("settings.channels.edit"))
                .child(crate::assets::icon("chevRight").size(px(13. * s)))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.present(Dialog::Channel(pkind, edit.clone()), window, cx)
                }));

            let row = div()
                .w_full()
                .px(px(14. * s))
                .py(px(13. * s))
                .rounded(px(RADIUS_PANEL * s))
                .bg(c.surface_raised)
                .border_1()
                .border_color(c.line_soft)
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10. * s))
                .child(grip)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(180. * s))
                        .flex()
                        .flex_col()
                        .gap(px(3. * s))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8. * s))
                                .child(
                                    div()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .text_size(px(14.5 * s))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(c.ink)
                                        .child(name.clone()),
                                )
                                .when(is_primary, |r| {
                                    r.child(self.pill(
                                        self.t("settings.channels.current"),
                                        PillTone::Blue,
                                        PillSize::Sm,
                                    ))
                                })
                                .when(!enabled, |r| {
                                    r.child(self.pill(
                                        self.t("settings.channels.disabled"),
                                        PillTone::Outline,
                                        PillSize::Sm,
                                    ))
                                }),
                        )
                        .child(
                            self.row()
                                .flex_wrap()
                                .gap(px(4. * s))
                                .text_size(px(12.5 * s))
                                .text_color(c.ink_3)
                                .when(show_provider_prefix, |r| {
                                    r.child(format!("{provider} · "))
                                })
                                .child(
                                    div()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(model_text),
                                ),
                        )
                        .child(status_line),
                )
                .child(
                    self.row()
                        .flex_wrap()
                        .flex_shrink_0()
                        .gap(px(8. * s))
                        .when(!test_unavailable, |r| {
                            r.child(self.ol_button(
                                ("verify", i),
                                self.t(if channel.last_test.as_ref().is_some_and(|t| !t.ok) {
                                    "settings.channels.reverify"
                                } else {
                                    "settings.channels.verify"
                                }),
                                ButtonVariant::Secondary,
                                ButtonSize::Sm,
                                cx,
                                move |view, _, cx| view.validate_channel(kind, id.clone(), cx),
                            ))
                        })
                        .child(enable_pill)
                        .child(edit_btn),
                );
            let mut item_box = div().w_full().flex().flex_col().gap(px(8. * s)).child(row);
            if let Some(status) = self.data.account_status.get(&channel.id) {
                item_box = item_box.child(
                    div()
                        .px(px(14. * s))
                        .py(px(10. * s))
                        .rounded(px(RADIUS_CONTROL * s))
                        .bg(c.surface_2)
                        .child(self.account_panel(&channel.id, status, cx)),
                );
            }
            list = list.child(item_box);
        }
        body = body.child(list);
        if let Some(failover) = self.channel_failover_section(
            kind,
            &channels,
            first_enabled_id,
            &providers,
            &prefs,
            current,
            cx,
        ) {
            body = body.child(failover);
        }
        body.child(self.label(self.t("settings.channels.orderHint")))
            .child(
                div()
                    .text_size(px(12. * s))
                    .text_color(c.ink_4)
                    .child(self.t("settings.providers.credentialStorageNotice")),
            )
    }

    fn channel_failover_section(
        &self,
        kind: ChannelKind,
        channels: &[&openless_core::Channel],
        active_id: Option<&str>,
        providers: &[openless_core::provider_rules::ProviderDescriptor],
        prefs: &openless_core::UserPreferences,
        current: PipelineMode,
        cx: &Context<Self>,
    ) -> Option<Div> {
        if current == PipelineMode::Deepseek || current == PipelineMode::Multimodal {
            return None;
        }
        let supported = |ch: &openless_core::Channel| {
            providers.iter().any(|d| {
                d.provider_type.as_str() == ch.provider_type
                    && (kind == ChannelKind::Llm
                        || d.auth_requirement
                            != openless_core::provider_rules::AuthRequirement::None)
            })
        };
        let primary = active_id.and_then(|id| channels.iter().copied().find(|c| c.id == id))?;
        if !primary.enabled || !supported(primary) || primary.provider_type == "lmstudio" {
            return None;
        }
        let approvals = match kind {
            ChannelKind::Asr => &prefs.asr_failover_channels,
            ChannelKind::Llm => &prefs.llm_failover_channels,
        };
        let choices: Vec<_> = channels
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, c)| c.enabled && Some(c.id.as_str()) != active_id && supported(c))
            .map(|(idx, ch)| {
                let approved = approvals
                    .iter()
                    .any(|a| a.id == ch.id && a.provider_type == ch.provider_type);
                (idx + 1, ch, approved)
            })
            .collect();
        if choices.is_empty() {
            return None;
        }

        let s = self.scale();
        let c = self.colors;
        let approved_count = choices.iter().filter(|(_, _, ok)| *ok).count();
        let expanded = match kind {
            ChannelKind::Asr => self.settings_ui.failover_expanded_asr,
            ChannelKind::Llm => self.settings_ui.failover_expanded_llm,
        };
        let title = self
            .t("settings.channels.failoverTitle")
            .replace("{{n}}", &approved_count.to_string());
        let desc = self.t(match kind {
            ChannelKind::Asr => "settings.channels.failoverAsr",
            ChannelKind::Llm => "settings.channels.failoverLlm",
        });

        let mut box_el = div()
            .w_full()
            .mt(px(4. * s))
            .flex()
            .flex_col()
            .gap(px(8. * s))
            .child(
                div()
                    .id(match kind {
                        ChannelKind::Asr => "failover-toggle-asr",
                        ChannelKind::Llm => "failover-toggle-llm",
                    })
                    .flex()
                    .items_center()
                    .gap(px(6. * s))
                    .cursor_pointer()
                    .text_size(px(13. * s))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c.ink_2)
                    .hover(move |st| st.text_color(c.ink))
                    .child(if expanded { "▾" } else { "▸" })
                    .child(title)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        match kind {
                            ChannelKind::Asr => {
                                view.settings_ui.failover_expanded_asr =
                                    !view.settings_ui.failover_expanded_asr;
                            }
                            ChannelKind::Llm => {
                                view.settings_ui.failover_expanded_llm =
                                    !view.settings_ui.failover_expanded_llm;
                            }
                        }
                        cx.notify();
                    })),
            );

        if expanded {
            let mut inner = div()
                .w_full()
                .p(px(12. * s))
                .rounded(px(RADIUS_CONTROL * s))
                .bg(c.surface_2)
                .border_1()
                .border_color(c.line_soft)
                .flex()
                .flex_col()
                .gap(px(8. * s))
                .child(
                    div()
                        .text_size(px(12. * s))
                        .line_height(px(19. * s))
                        .text_color(c.ink_3)
                        .child(desc),
                );
            for (rank, ch, approved) in choices {
                let ch_id = ch.id.clone();
                let ch_type = ch.provider_type.clone();
                let preset_label = providers
                    .iter()
                    .find(|p| p.provider_type.as_str() == ch.provider_type)
                    .map(|p| self.t(&format!("settings.providers.presets.{}", p.label_key)))
                    .unwrap_or_else(|| ch.provider_type.clone());
                let label = if ch.name.trim().is_empty() {
                    format!("{rank}. {preset_label}")
                } else {
                    format!("{rank}. {}", ch.name.trim())
                };
                inner = inner.child(
                    div()
                        .w_full()
                        .py(px(4. * s))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10. * s))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(13. * s))
                                .text_color(c.ink)
                                .child(label),
                        )
                        .child(self.ol_switch(
                            ("failover", rank),
                            approved,
                            true,
                            self.pending,
                            cx,
                            move |view, next, _, cx| {
                                let ch_id = ch_id.clone();
                                let ch_type = ch_type.clone();
                                view.update_setting(cx, move |p| {
                                    let list = match kind {
                                        ChannelKind::Asr => &mut p.asr_failover_channels,
                                        ChannelKind::Llm => &mut p.llm_failover_channels,
                                    };
                                    list.retain(|a| a.id != ch_id);
                                    if next {
                                        list.push(openless_core::shared_types::BackupChannel {
                                            id: ch_id,
                                            provider_type: ch_type,
                                        });
                                    }
                                });
                            },
                        )),
                );
            }
            box_el = box_el.child(inner);
        }

        Some(box_el)
    }

    fn perform_model(
        &mut self,
        target: &LocalAsrTarget,
        cx: &mut Context<Self>,
        task: impl Future<Output = anyhow::Result<()>> + Send + 'static,
    ) {
        let runtime = target.runtime;
        let id = target.model_id().to_owned();
        if !self.model_ops.insert((runtime, id.clone())) {
            return;
        }
        self.notice = None;
        let sender = self.sender.clone();
        tokio::spawn(async move {
            let result = task.await;
            let _ = sender
                .send(crate::Message::ModelOpFinished(runtime, id, result))
                .await;
        });
        cx.notify();
    }

    fn experiment_models(&self, cx: &Context<Self>) -> Div {
        use openless_core::experimental_asr::ExperimentalAsrPhase as Phase;
        let s = self.scale();
        let c = self.colors;
        let mut panel = div()
            .w_full()
            .max_w(px(1000. * s))
            .mx_auto()
            .flex()
            .flex_col()
            .gap(px(12. * s))
            .child(
                div()
                    .text_size(px(13. * s))
                    .text_color(c.ink_3)
                    .child(self.t("experimentalAsr.description")),
            );
        let Some(service) = &self.backend.services().experimental_asr else {
            return panel.child(self.empty_state_card(
                "mic",
                EmptyStateKind::Neutral,
                self.t("experimentalAsr.desktopRuntimeRequired"),
                None,
                None,
            ));
        };
        for (i, item) in self.data.experimental_models.iter().enumerate() {
            let model = item.model;
            let enabled = item.enabled;
            let loading = matches!(
                item.phase,
                Phase::Downloading | Phase::Preparing | Phase::Removing
            );
            let phase = serde_json::to_value(item.phase).unwrap_or_default();
            let phase_tone = match item.phase {
                Phase::Ready => PillTone::Ok,
                Phase::Failed => PillTone::Warn,
                Phase::Downloading | Phase::Preparing => PillTone::Blue,
                _ => PillTone::Default,
            };
            let mut row = self
                .row()
                .flex_wrap()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(140. * s))
                        .text_size(px(14. * s))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.ink)
                        .child(model.name()),
                )
                .child(self.pill(
                    self.t(&format!(
                        "experimentalAsr.phases.{}",
                        phase.as_str().unwrap_or("disabled")
                    )),
                    phase_tone,
                    PillSize::Sm,
                ));
            if item.available || enabled {
                let task = service.clone();
                let retry = item.phase == Phase::Failed;
                row = row.child(self.ol_button(
                    ("experiment-enable", i),
                    self.t(if retry {
                        "experimentalAsr.retry"
                    } else if enabled {
                        "settings.advanced.disable"
                    } else {
                        "settings.advanced.enable"
                    }),
                    if enabled && !retry {
                        ButtonVariant::Secondary
                    } else {
                        ButtonVariant::Blue
                    },
                    ButtonSize::Sm,
                    cx,
                    move |view, _, cx| {
                        let task = task.clone();
                        view.perform_model(&model.target(), cx, async move {
                            tokio::task::spawn_blocking(move || {
                                task.set_enabled(model, retry || !enabled)
                            })
                            .await??;
                            Ok(())
                        });
                    },
                ));
            }
            if !enabled && item.downloaded_bytes > 0 && !loading {
                let task = service.clone();
                row = row.child(self.ol_icon_button(
                    ("experiment-delete", i),
                    "trash",
                    self.t("experimentalAsr.deleteSupportLibrary"),
                    ButtonVariant::DangerGhost,
                    ButtonSize::Sm,
                    cx,
                    move |view, window, cx| {
                        if view
                            .model_ops
                            .contains(&(model.target().runtime, model.model_id().to_owned()))
                        {
                            return;
                        }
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
                        view.perform_model(&model.target(), cx, async move {
                            if reply.await? == 0 {
                                task.delete_model(model).await?;
                            }
                            Ok(())
                        });
                    },
                ));
            }
            let mut card = self.card().rounded(px(RADIUS_CARD * s)).child(row);
            if let Some(reason) = &item.unavailable_reason {
                card = card.child(self.label(self.t(&format!("experimentalAsr.{reason}"))));
            }
            if let Some(error) = &item.error {
                card = card.child(
                    div()
                        .text_size(px(12. * s))
                        .text_color(c.err)
                        .child(error.clone()),
                );
            }
            if loading && item.total_bytes > 0 {
                let progress = item.downloaded_bytes as f32 / item.total_bytes as f32;
                card = card.child(
                    div().w_full().rounded_full().bg(c.surface_2).child(
                        div()
                            .w(gpui::relative(progress.clamp(0., 1.)))
                            .h(px(5. * s))
                            .bg(c.blue)
                            .rounded_full(),
                    ),
                );
            }
            if item.needs_guidance && item.phase == Phase::Ready {
                let task = service.clone();
                card = card.child(self.ol_button(
                    ("open-channels", i),
                    self.t("experimentalAsr.openChannels"),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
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
        let s = self.scale();
        let c = self.colors;
        let prefs = self.backend.get_preferences();
        let mut container = div()
            .w_full()
            .max_w(px(1000. * s))
            .mx_auto()
            .flex()
            .flex_col()
            .gap(px(12. * s));
        if prefs.pipeline_mode == PipelineMode::Multimodal {
            container = container.child(self.empty_state_row(
                EmptyStateKind::Neutral,
                self.t("settings.providers.pipelineIsolationNotice"),
                Some(
                    self.ol_button(
                        "switch-traditional",
                        self.t("settings.providers.pipelineModeTraditional"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |view, _, cx| {
                            view.update_setting(cx, |p| {
                                p.pipeline_mode = PipelineMode::Traditional;
                                p.multimodal_pipeline_enabled = false;
                            });
                        },
                    )
                    .into_any_element(),
                ),
            ));
        }
        let mut list = self.card().gap(px(10. * s));
        for (i, model) in self.data.models.iter().enumerate() {
            let target = model.target.clone();
            let test_target = target.clone();
            let delete_target = target.clone();
            let installed = model.installed;
            let runtime_status = self
                .data
                .model_runtimes
                .iter()
                .find(|st| st.runtime == target.runtime);
            let is_active = runtime_status.is_some_and(|st| {
                st.active_model == target.model_id()
                    || st.model_id.as_deref() == Some(target.model_id())
            });
            let restart_required = runtime_status.is_some_and(|st| st.restart_required);
            let loaded = is_active && runtime_status.is_some_and(|st| st.loaded);

            let key = (target.runtime, target.model_id().to_owned());
            let progress = self.downloads.get(&key);
            // Manifest lookup is already cancellable before the first byte event.
            if progress.is_some() || (!installed && self.model_ops.contains(&key)) {
                let (pct, size) = match progress {
                    Some(p) if p.bytes_total > 0 => (
                        (p.bytes_downloaded as f32 / p.bytes_total as f32).clamp(0., 1.),
                        format!("{}%", p.bytes_downloaded.saturating_mul(100) / p.bytes_total),
                    ),
                    Some(p) => (0., format!("{} MiB", p.bytes_downloaded / 1_048_576)),
                    None => (0., self.t("common.loading")),
                };
                list = list.child(
                    div()
                        .w_full()
                        .p(px(12. * s))
                        .rounded(px(RADIUS_PANEL * s))
                        .bg(c.surface)
                        .flex()
                        .flex_col()
                        .gap(px(8. * s))
                        .child(
                            self.row()
                                .child(
                                    div()
                                        .flex_1()
                                        .text_size(px(13.5 * s))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(c.ink)
                                        .child(model.display_name.clone()),
                                )
                                .child(self.pill(size, PillTone::Blue, PillSize::Sm))
                                .child(self.ol_button(
                                    ("cancel-download", i),
                                    self.t("localAsr.cancelDownload"),
                                    ButtonVariant::Secondary,
                                    ButtonSize::Sm,
                                    cx,
                                    move |view, _, _| {
                                        let backend = view.backend.clone();
                                        let sender = view.sender.clone();
                                        let target = target.clone();
                                        tokio::spawn(async move {
                                            let engine = &backend.services().local_asr;
                                            let res = match target.runtime {
                                                openless_core::LocalAsrRuntime::Foundry => {
                                                    engine.cancel_prepare(target.runtime).await
                                                }
                                                _ => engine.cancel_download(target).await,
                                            };
                                            if let Err(error) = res {
                                                let _ = sender
                                                    .send(crate::Message::Failure(
                                                        error.to_string(),
                                                    ))
                                                    .await;
                                            }
                                        });
                                    },
                                )),
                        )
                        .child(
                            div().w_full().rounded_full().bg(c.surface_2).child(
                                div()
                                    .w(gpui::relative(pct))
                                    .h(px(4. * s))
                                    .rounded_full()
                                    .bg(c.blue),
                            ),
                        ),
                );
                continue;
            }
            let action_label = if is_active {
                self.t("settings.channels.current")
            } else if installed {
                self.t("settings.channels.enabled")
            } else {
                self.t("localAsr.download")
            };
            let mut row = div()
                .w_full()
                .px(px(14. * s))
                .py(px(12. * s))
                .rounded(px(RADIUS_PANEL * s))
                .bg(if is_active { c.blue_soft } else { c.surface })
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8. * s))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(140. * s))
                        .flex()
                        .flex_col()
                        .gap(px(2. * s))
                        .child(
                            div()
                                .text_size(px(13.5 * s))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(c.ink)
                                .child(model.display_name.clone()),
                        )
                        .child(self.label(model.family.clone())),
                );
            if restart_required && is_active {
                row = row.child(self.pill("Restart required", PillTone::Warn, PillSize::Sm));
            } else if loaded {
                row = row.child(self.pill(
                    self.t("settings.channels.current"),
                    PillTone::Ok,
                    PillSize::Sm,
                ));
            } else if is_active {
                row = row.child(self.pill(
                    self.t("settings.channels.current"),
                    PillTone::Blue,
                    PillSize::Sm,
                ));
            }
            row = row
                .when(installed, |row| {
                    row.child(self.ol_icon_button(
                        ("model-delete", i),
                        "trash",
                        self.t("common.delete"),
                        ButtonVariant::DangerGhost,
                        ButtonSize::Sm,
                        cx,
                        move |view, window, cx| {
                            if view.model_ops.contains(&key) {
                                return;
                            }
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
                            view.perform_model(&delete_target, cx, async move {
                                if answer.await? == 0 {
                                    backend.services().local_asr.delete_model(target).await?;
                                }
                                Ok(())
                            });
                        },
                    ))
                })
                .when(installed, |row| {
                    row.child(self.ol_button(
                        ("test-model", i),
                        self.t("localAsr.test"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        move |view, _, cx| {
                            let backend = view.backend.clone();
                            let sender = view.sender.clone();
                            let target = test_target.clone();
                            view.perform_model(&test_target, cx, async move {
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
                .child(self.ol_button(
                    ("model", i),
                    action_label,
                    if is_active {
                        ButtonVariant::Secondary
                    } else if installed {
                        ButtonVariant::Blue
                    } else {
                        ButtonVariant::Primary
                    },
                    ButtonSize::Sm,
                    cx,
                    move |view, _, cx| {
                        let backend = view.backend.clone();
                        let operation = target.clone();
                        view.perform_model(&target, cx, async move {
                            let target = operation;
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
                    },
                ));
            list = list.child(row);
            if let Some(result) = self
                .tested_model
                .as_ref()
                .filter(|result| result.target == model.target)
            {
                list = list.child(
                    self.inset_frame()
                        .p(px(12. * s))
                        .gap(px(6. * s))
                        .child(self.pill(
                            format!(
                                "{} · {} ms + {} ms",
                                result.backend, result.load_ms, result.transcribe_ms
                            ),
                            PillTone::Ok,
                            PillSize::Sm,
                        ))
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
        container.child(list)
    }
}
