use gpui::{AnyElement, Context, Div, FontWeight, Window, div, prelude::*, px, uniform_list};
use gpui_component::input::Input;
use openless_core::{ChannelKind, ProviderSlot, app_style_routing::AppStyleAssignment};

use super::{Desktop, Dialog, Page};
use crate::locale::LANGUAGES;

impl Desktop {
    pub(super) fn body(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        if matches!(self.page, Page::History | Page::QuickNote) {
            return self.history(cx).into_any_element();
        }
        let body = match self.page {
            Page::Guide => unreachable!(),
            Page::Sync => self.sync_page(cx),
            Page::Overview => self.dashboard(window, cx),
            Page::Usage => self.usage(),
            Page::Vocabulary | Page::Corrections => self.dictionary(cx),
            Page::Translation => self.languages(cx),
            Page::Styles | Page::AppStyles | Page::Marketplace => self.styles(cx),
            Page::Ask => self.ask(cx),
            Page::Settings => self.settings_page(cx),
            Page::Services => self.services(cx),
            Page::Models => self.models(cx),
            Page::History | Page::QuickNote => unreachable!(),
        };
        div()
            .id(self.page.title())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(body)
            .when(self.loading, |column| {
                column.child(self.label(self.t("common.loading")))
            })
            .into_any_element()
    }

    fn usage(&self) -> Div {
        let mut card = self.card();
        if self.data.usage.is_empty() {
            card = card.child(self.label(self.t("overview.metricNoData")));
        }
        for item in &self.data.usage {
            let time = chrono::DateTime::from_timestamp_millis(item.occurred_at_ms)
                .map(|time| {
                    time.with_timezone(&chrono::Local)
                        .format("%Y-%m-%d %H:%M")
                        .to_string()
                })
                .unwrap_or_default();
            let model = item
                .model
                .clone()
                .or_else(|| item.provider.clone())
                .unwrap_or_default();
            let total = item.input_tokens.unwrap_or(0) + item.output_tokens.unwrap_or(0);
            card = card.child(
                self.row()
                    .child(self.label(time))
                    .child(div().flex_1().truncate().child(model))
                    .child(format!("{:?}", item.kind))
                    .child(self.label(format!("{total} tokens")))
                    .child(self.label(format!("{:?}", item.outcome))),
            );
        }
        card
    }

    fn history(&self, cx: &Context<Self>) -> Div {
        let query = self.input.read(cx).value().trim().to_lowercase();
        let indices: Vec<_> = self
            .data
            .history
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                (query.is_empty()
                    || entry.final_text.to_lowercase().contains(&query)
                    || entry.raw_transcript.to_lowercase().contains(&query))
                .then_some(index)
            })
            .collect();
        let selected = self
            .selected
            .as_ref()
            .and_then(|id| {
                indices
                    .iter()
                    .find(|index| self.data.history[**index].id == *id)
            })
            .or_else(|| indices.first())
            .map(|index| &self.data.history[*index]);
        let selected_id = selected.map(|entry| entry.id.clone());
        let search = self
            .row()
            .child(div().flex_1().child(Input::new(&self.input)))
            .when(self.page == Page::QuickNote, |row| {
                row.child(self.record_button(true, cx))
            });
        let list = uniform_list(
            "entries",
            indices.len(),
            cx.processor(move |view, range: std::ops::Range<usize>, _, cx| {
                let colors = view.colors;
                range
                    .filter_map(|index| {
                        let item = view.data.history.get(*indices.get(index)?)?;
                        let id = item.id.clone();
                        let text = if item.final_text.is_empty() {
                            &item.raw_transcript
                        } else {
                            &item.final_text
                        };
                        Some(
                            div()
                                .id(("item", index))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .h(px(68.))
                                .p_3()
                                .rounded_lg()
                                .cursor_pointer()
                                .when(selected_id.as_ref() == Some(&id), |row| {
                                    row.bg(colors.muted)
                                })
                                .hover(move |row| row.bg(colors.muted))
                                .child(div().truncate().child(text.clone()))
                                .child(view.label(item.created_at.clone()).truncate())
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.player = None;
                                    view.selected = Some(id.clone());
                                    cx.notify();
                                })),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .flex_1()
        .min_h_0();
        let mut detail = self.card().flex_1().h_full();
        if let Some(entry) = selected {
            let id = entry.id.clone();
            let text = entry.final_text.clone();
            let raw = entry.raw_transcript.clone();
            detail = detail
                .child(
                    self.row()
                        .child(
                            self.label(entry.app_name.clone().unwrap_or_default())
                                .flex_1(),
                        )
                        .child(self.button(
                            "copy",
                            self.t("common.copy"),
                            cx,
                            move |view, _, cx| view.copy(text.clone(), cx),
                        ))
                        .child(self.button(
                            "delete",
                            self.t("common.delete"),
                            cx,
                            move |view, window, cx| {
                                view.present(Dialog::Delete(view.page, id.clone()), window, cx);
                            },
                        )),
                )
                .child(
                    div()
                        .id("entry-text")
                        .flex_1()
                        .overflow_y_scroll()
                        .child(self.history_actions(entry, cx))
                        .child(entry.final_text.clone())
                        .when(entry.raw_transcript != entry.final_text, |column| {
                            column
                                .child(self.label(self.t("history.rawLabel")).mt_4().mb_2())
                                .child(raw)
                        }),
                );
        } else {
            let key = if self.loading {
                "common.loading"
            } else {
                "overview.metricNoData"
            };
            detail = detail.child(self.label(self.t(key)));
        }
        div()
            .flex()
            .flex_col()
            .gap_3()
            .flex_1()
            .min_h_0()
            .child(search)
            .child(self.row().flex_1().min_h_0().child(list).child(detail))
    }

    fn form(&self, label: &str, cx: &Context<Self>) -> Div {
        self.row()
            .child(div().min_w_0().flex_1().child(Input::new(&self.input)))
            .when(self.page == Page::Corrections, |row| {
                row.child("→")
                    .child(div().min_w_0().flex_1().child(Input::new(&self.secondary)))
            })
            .child(
                self.button("submit", self.t(label), cx, Self::submit)
                    .bg(self.colors.ink)
                    .text_color(self.colors.surface),
            )
    }

    fn dictionary(&self, cx: &Context<Self>) -> Div {
        let vocab = self.page == Page::Vocabulary;
        let mut panel = self.card().child(self.form("common.add", cx));
        if vocab && self.data.words.is_empty() && !self.loading {
            panel = panel.child(self.label(self.t("vocab.empty")));
        }
        let items = if vocab {
            self.data
                .words
                .iter()
                .map(|entry| (&entry.id, entry.enabled))
                .collect::<Vec<_>>()
        } else {
            self.data
                .rules
                .iter()
                .map(|entry| (&entry.id, entry.enabled))
                .collect()
        };
        for (index, (id, enabled)) in items.into_iter().enumerate() {
            let target = id.clone();
            let edit = id.clone();
            let remove = id.clone();
            let label = self.item_label(self.page, id);
            let toggle = self.t(if enabled {
                "settings.advanced.disable"
            } else {
                "settings.advanced.enable"
            });
            panel = panel.child(
                self.row()
                    .py_1()
                    .child(
                        div()
                            .flex_1()
                            .child(label)
                            .when(!enabled, |text| text.text_color(self.colors.subtle)),
                    )
                    .child(
                        self.button(("toggle", index), toggle, cx, move |view, _, cx| {
                            let backend = view.backend.clone();
                            let id = target.clone();
                            view.perform(cx, async move {
                                if vocab {
                                    backend.set_vocabulary_enabled(&id, !enabled)?;
                                } else {
                                    backend.set_correction_rule_enabled(&id, !enabled)?;
                                }
                                Ok(())
                            });
                        }),
                    )
                    .when(vocab, |row| {
                        row.child(self.button(
                            ("edit", index),
                            self.t("vocab.edit"),
                            cx,
                            move |view, window, cx| {
                                view.present(Dialog::EditWord(edit.clone()), window, cx);
                            },
                        ))
                    })
                    .child(self.button(
                        ("remove", index),
                        self.t("common.delete"),
                        cx,
                        move |view, window, cx| {
                            view.present(Dialog::Delete(view.page, remove.clone()), window, cx);
                        },
                    )),
            );
        }
        panel
    }

    fn languages(&self, cx: &Context<Self>) -> Div {
        let mut panel = self
            .card()
            .child(self.label(self.t("translation.desc")))
            .child(self.form("common.add", cx));
        for (index, language) in self.data.languages.iter().enumerate() {
            let target = language.clone();
            let active = self.data.selected_language == *language;
            panel = panel.child(
                self.button(
                    ("language", index),
                    language.clone(),
                    cx,
                    move |view, _, cx| {
                        let backend = view.backend.clone();
                        let next = (!active).then(|| target.clone());
                        view.perform(cx, async move {
                            backend.select_translation_target(next)?;
                            Ok(())
                        });
                    },
                )
                .when(active, |button| {
                    button.bg(self.colors.muted).text_color(self.colors.accent)
                }),
            );
        }
        panel
    }

    fn styles(&self, cx: &Context<Self>) -> Div {
        let mut column = div().flex().flex_col().gap_3();
        if self.page == Page::Marketplace {
            column = column.child(self.form("marketplace.refreshBtn", cx));
            for (index, item) in self.data.marketplace.iter().enumerate() {
                let id = item.id.clone();
                column = column.child(
                    self.card()
                        .child(
                            self.row()
                                .child(div().flex_1().child(item.name.clone()))
                                .child(self.button(
                                    ("install", index),
                                    self.t("marketplace.installBtn"),
                                    cx,
                                    move |view, _, cx| {
                                        let backend = view.backend.clone();
                                        let id = id.clone();
                                        view.perform(cx, async move {
                                            backend.services().marketplace.install(id).await?;
                                            Ok(())
                                        });
                                    },
                                )),
                        )
                        .child(self.label(item.description.clone())),
                );
            }
            return column;
        }
        if let Some(routing) = &self.data.routing {
            for (i, app) in routing.apps.iter().enumerate() {
                let mut options = self.row().flex_wrap();
                for (j, pack) in self
                    .data
                    .packs
                    .iter()
                    .enumerate()
                    .filter(|(_, pack)| pack.enabled)
                {
                    let selected = app.style_pack_id.as_ref() == Some(&pack.id);
                    let app_id = app.app.id.clone();
                    let pack_id = pack.id.clone();
                    options = options.child(
                        self.button(
                            ("assignment", i * self.data.packs.len() + j),
                            pack.name.clone(),
                            cx,
                            move |view, _, cx| {
                                let assignment = AppStyleAssignment::App {
                                    app_id: app_id.clone(),
                                    style_pack_id: (!selected).then(|| pack_id.clone()),
                                };
                                let backend = view.backend.clone();
                                view.perform(cx, async move {
                                    backend.set_app_style_assignment(assignment)?;
                                    Ok(())
                                });
                            },
                        )
                        .when(selected, |button| button.bg(self.colors.muted)),
                    );
                }
                column = column.child(self.card().child(app.app.name.clone()).child(options));
            }
            return column;
        }
        let active = self.backend.get_preferences().active_style_pack_id;
        for (index, pack) in self.data.packs.iter().enumerate() {
            let id = pack.id.clone();
            let edit = id.clone();
            let label = self.t(if active == id {
                "style.currentDefault"
            } else {
                "style.ariaSetDefault"
            });
            column = column.child(
                self.card()
                    .child(
                        self.row()
                            .child(
                                div()
                                    .flex_1()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(pack.name.clone()),
                            )
                            .child(self.button(
                                ("edit", index),
                                self.t("style.pack.edit"),
                                cx,
                                move |view, window, cx| {
                                    view.present(Dialog::EditStyle(edit.clone()), window, cx);
                                },
                            ))
                            .child(
                                self.button(("activate", index), label, cx, move |view, _, cx| {
                                    let backend = view.backend.clone();
                                    let id = id.clone();
                                    view.perform(cx, async move {
                                        backend.activate_style_pack(&id)?;
                                        Ok(())
                                    });
                                })
                                .when(active == pack.id, |button| {
                                    button.text_color(self.colors.accent)
                                }),
                            ),
                    )
                    .child(self.label(pack.description.clone())),
            );
        }
        column
    }

    fn ask(&self, cx: &Context<Self>) -> Div {
        let mut panel = div().flex().flex_col().gap_3();
        if let Some(qa) = &self.data.conversation {
            if qa.messages.is_empty() {
                panel = panel.child(div().p_6().child(self.t("qa.emptyTitle")));
            }
            for (i, message) in qa.messages.iter().enumerate() {
                let content = message.content.clone();
                panel = panel.child(
                    self.card()
                        .when(message.role == "user", |card| card.bg(self.colors.muted))
                        .child(content.clone())
                        .child(
                            self.button(
                                ("copy-answer", i),
                                self.t("common.copy"),
                                cx,
                                move |view, _, cx| view.copy(content.clone(), cx),
                            )
                            .justify_end(),
                        ),
                );
            }
        }
        panel
            .child(self.form("qa.composerSend", cx))
            .child(self.button(
                "voice-turn",
                self.t("qa.mobileRecordStart"),
                cx,
                |view, _, cx| {
                    let backend = view.backend.clone();
                    view.perform(cx, async move {
                        backend.services().qa.toggle_recording().await?;
                        Ok(())
                    });
                },
            ))
    }

    fn settings_page(&self, cx: &Context<Self>) -> Div {
        let mut panel = self
            .card()
            .child(
                self.row()
                    .child(self.link("services", "modal.sections.services", Page::Services, cx))
                    .child(self.link("sync", "modal.sections.cloudServices", Page::Sync, cx))
                    .child(self.link("models", "modal.serviceViews.models", Page::Models, cx)),
            )
            .child(self.link("guide", "desktopGuide.reopen", Page::Guide, cx))
            .child(self.label(self.t("settings.theme.label")));
        let mut themes = self.row();
        for theme in ["system", "light", "dark"] {
            themes = themes.child(
                self.button(
                    theme,
                    self.t(&format!("settings.theme.{theme}")),
                    cx,
                    move |view, window, cx| {
                        view.preference(window, cx, |prefs| prefs.theme = theme.into());
                    },
                )
                .when(self.settings.theme == theme, |button| {
                    button.bg(self.colors.muted)
                }),
            );
        }
        panel = panel
            .child(themes)
            .child(self.label(self.t("settings.language.label")));
        let mut locales = self.row().flex_wrap();
        for (code, label) in std::iter::once(("system", self.t("settings.language.followSystem")))
            .chain(LANGUAGES.map(|(code, label)| (code, label.to_owned())))
        {
            locales = locales.child(
                self.button(
                    gpui::SharedString::from(format!("lang-{code}")),
                    label,
                    cx,
                    move |view, window, cx| {
                        view.preference(window, cx, |prefs| prefs.locale = code.into());
                    },
                )
                .when(self.settings.locale == code, |button| {
                    button.bg(self.colors.muted)
                }),
            );
        }
        panel = panel
            .child(locales)
            .child(self.label(self.t("modal.personalize.font")));
        let mut scales = self.row();
        for (scale, key) in [
            ("small", "fontSmall"),
            ("medium", "fontMedium"),
            ("large", "fontLarge"),
        ] {
            scales = scales.child(
                self.button(
                    scale,
                    self.t(&format!("modal.personalize.{key}")),
                    cx,
                    move |view, window, cx| {
                        view.preference(window, cx, |prefs| prefs.font_scale = scale.into());
                    },
                )
                .when(self.settings.font_scale == scale, |button| {
                    button.bg(self.colors.muted)
                }),
            );
        }
        panel = panel
            .child(scales)
            .child(self.label(self.t("settings.recording.microphoneLabel")));
        let prefs = self.backend.get_preferences();
        for (i, device) in std::iter::once(String::new())
            .chain(self.data.microphones.iter().cloned())
            .enumerate()
        {
            let selected = device == prefs.microphone_device_name;
            let label = if device.is_empty() {
                self.t("settings.recording.microphoneDefault")
            } else {
                device.clone()
            };
            panel = panel.child(
                self.button(("microphone", i), label, cx, move |view, _, cx| {
                    let name = device.clone();
                    view.update_setting(cx, move |prefs| prefs.microphone_device_name = name);
                })
                .when(selected, |button| button.bg(self.colors.muted)),
            );
        }
        panel
            .child(self.permission_controls(cx))
            .child(self.label(format!("OpenLess {}", env!("CARGO_PKG_VERSION"))))
    }

    fn services(&self, cx: &Context<Self>) -> Div {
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

    fn models(&self, cx: &Context<Self>) -> Div {
        let mut list = self.card();
        for (i, model) in self.data.models.iter().enumerate() {
            let target = model.target.clone();
            let installed = model.installed;
            let label = self.t(if installed {
                "settings.channels.enabled"
            } else {
                "localAsr.download"
            });
            list = list.child(
                self.row()
                    .child(div().flex_1().child(model.display_name.clone()))
                    .child(self.label(model.family.clone()))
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
        }
        list
    }
}
