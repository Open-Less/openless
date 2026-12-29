use super::*;
use crate::actions::MenuEntry;
use gpui_component::text::TextView;

fn empty_transcript_error(lang: Language, code: Option<&str>) -> Option<SharedString> {
    code.and_then(|code| match code {
        "insertOutcomeUnknown" | "selectionPolishWriteUnconfirmed" => {
            Some(lang.t("desktop.insertUnconfirmed"))
        }
        "insertTargetChanged" => Some(lang.t("history.failedHint.insertTargetChanged")),
        "insertAccessRequired" => Some(lang.t("desktop.insertBlocked")),
        "insertClipboardProtected" => Some(lang.t("desktop.clipboardProtected")),
        other => lang.find(&format!("history.failedStatus.{other}")),
    })
}

fn copy_payload(record: &DictationSession, tab: Tab, displayed: &SharedString) -> SharedString {
    if tab == Tab::Result && !record.final_text.trim().is_empty() && !record.references.is_empty() {
        record.final_text.clone().into()
    } else {
        displayed.clone()
    }
}

fn pipeline_identity(
    provider: Option<&str>,
    model: Option<&str>,
) -> (Option<SharedString>, SharedString) {
    let provider = provider.map(str::trim).filter(|name| !name.is_empty());
    let model = model.map(str::trim).filter(|name| !name.is_empty());
    match (provider, model) {
        (Some(provider), Some(model)) if provider != model => (
            Some(format!("{provider} · ").into()),
            model.to_owned().into(),
        ),
        _ => (None, model.or(provider).unwrap_or("—").to_owned().into()),
    }
}

fn is_raw_only_entry(r: &DictationSession) -> bool {
    let orig = original_transcript(r);
    orig.trim().is_empty() || r.final_text.trim().is_empty() || r.final_text == orig
}

fn build_record_tabs(
    s: &Workspace,
    r: &DictationSession,
    style: SharedString,
    recognition: &Option<Result<SharedString, SharedString>>,
    pending: Option<Pending>,
) -> Vec<(Tab, SharedString)> {
    let orig = original_transcript(r).trim();
    let final_text = r.final_text.trim();
    let raw_only = is_raw_only_entry(r);
    let selection_or_edit = matches!(
        r.source,
        HistorySource::SelectionPolish
            | HistorySource::SelectionVoiceEdit
            | HistorySource::VoiceEdit
    );
    let is_raw_pack = r.style_pack_id.as_deref() == Some("builtin.raw");
    let summary = if raw_only && (!orig.is_empty() || is_raw_pack || final_text.is_empty()) {
        s.t("history.rawLabel")
    } else if selection_or_edit || is_raw_pack {
        style
    } else {
        format!("{} · {style}", s.t("history.stepPolish")).into()
    };
    let mut tabs = Vec::with_capacity(4);
    let latest = s.history.polish.as_ref().and_then(|v| v.results.first());
    tabs.push((Tab::Result, summary));
    if !raw_only {
        tabs.push((Tab::Original, s.t("history.rawLabel")))
    }
    if s.history.polish.is_some() {
        tabs.push((
            Tab::Polish,
            latest
                .map(|v| v.title.clone())
                .unwrap_or_else(|| s.t("history.repolish.pendingTab")),
        ));
    }
    if recognition.is_some() || pending == Some(Pending::Recognition) {
        tabs.push((Tab::Recognition, s.t("history.retranscribeTab")));
    }
    tabs
}

fn document_tabs(
    p: Palette,
    ws: &Entity<Workspace>,
    tabs: Vec<(Tab, SharedString)>,
    selected: Tab,
) -> Div {
    let segments = p.segments();
    segments
        .track()
        .flex_shrink()
        .hover_group("history-tabs")
        .children(tabs.into_iter().map(|(value, title)| {
            let active = value == selected;
            segments
                .option(("content", value as usize), title.clone(), active)
                .min_w_0()
                .flex_shrink()
                .max_w(dp(186.))
                .px(dp(8.))
                .child(p.truncated(
                    title,
                    12.,
                    FontWeight::MEDIUM,
                    if active { p.ink } else { p.muted },
                ))
                .on_press(Workspace::ws_click(ws, move |s, _, cx| {
                    s.history.tab_dir = if (value as usize) >= (s.history.tab as usize) {
                        1
                    } else {
                        -1
                    };
                    s.history.tab = value;
                    s.history.content.set_offset(Point::default());
                    cx.notify()
                }))
        }))
}

fn document_panel(p: Palette, tabs: Div, content: AnyElement, copy: Stateful<Div>) -> Div {
    col()
        .gap(dp(8.))
        .child(
            row()
                .id("record-tabs")
                .w_full()
                .flex_none()
                .justify_between()
                .gap(dp(8.))
                .child(tabs)
                .child(copy),
        )
        .child(
            col()
                .flex_1()
                .rounded(radius::inner(radius::CARD, 16.))
                .bg(p.bg)
                .overflow_hidden()
                .child(content),
        )
}

pub(super) struct HistoryDocumentView {
    workspace: WeakEntity<Workspace>,
    record_index: usize,
    tab: Tab,
    has_audio: bool,
}

impl Render for HistoryDocumentView {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(ws) = self.workspace.upgrade() else {
            return div();
        };
        let (p, lang, r, tab, has_audio, pending, recognition, content_scroll, tab_dir) = {
            let s = ws.read(cx);
            let Some(r) = s.records.get(self.record_index) else {
                return div();
            };
            (
                s.p,
                s.lang,
                r.clone(),
                self.tab,
                self.has_audio,
                s.history.pending,
                s.history.recognition.clone(),
                s.history.content.clone(),
                s.history.tab_dir,
            )
        };
        let s = ws.read(cx);
        let style = s.history_style(&r);
        let tabs = build_record_tabs(s, &r, style, &recognition, pending);
        let latest = s.history.polish.as_ref().and_then(|v| v.results.first());
        let controls = document_tabs(p, &ws, tabs, tab);
        let text: SharedString = match tab {
            Tab::Original => original_transcript(&r).to_owned().into(),
            Tab::Result => {
                if r.final_text.trim().is_empty() {
                    original_transcript(&r).to_owned().into()
                } else {
                    display_text(&r, lang).into()
                }
            }
            Tab::Polish => latest.map(|v| v.text.clone()).unwrap_or_default(),
            Tab::Recognition => recognition
                .as_ref()
                .and_then(|v| v.as_ref().ok())
                .cloned()
                .unwrap_or_default(),
        };
        let copy_text = copy_payload(&r, tab, &text);
        let materials_el = (!r.references.is_empty() && matches!(tab, Tab::Original | Tab::Result))
            .then(|| s.materials_for(&ws, &r));
        let copy_hint = s.t(
            if tab == Tab::Original && !original_transcript(&r).is_empty() {
                "history.copyOriginal"
            } else {
                "common.copy"
            },
        );
        let cached_html = if tab == Tab::Original && !text.trim().is_empty() {
            let text_hash = {
                use std::hash::{DefaultHasher, Hash, Hasher};
                let mut h = DefaultHasher::new();
                text.hash(&mut h);
                h.finish()
            };
            let mut slot = s.history.escaped_html.borrow_mut();
            if let Some((ref id, hash, ref html)) = *slot
                && id == &r.id
                && hash == text_hash
            {
                Some(html.clone())
            } else {
                let escaped: SharedString = text
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;")
                    .replace('\n', "<br>")
                    .into();
                *slot = Some((r.id.clone(), text_hash, escaped.clone()));
                Some(escaped)
            }
        } else {
            None
        };
        let empty_or_error_el: Option<AnyElement> =
            if tab == Tab::Recognition && pending == Some(Pending::Recognition) {
                Some(crate::skeleton::detail_lines("retranscribe-skel", p).into_any_element())
            } else if tab == Tab::Recognition
                && let Some(Err(error)) = &recognition
            {
                let retry_id = r.id.clone();
                let busy = pending == Some(Pending::Recognition);
                let mut failed = s
                    .empty_state(
                        "history-retranscribe-failed",
                        EmptySize::Card,
                        EmptyKind::Failed,
                        s.t("emptyStates.failed.retranscribeTitle"),
                    )
                    .icon("circle-alert")
                    .details(
                        Some(error.clone()),
                        s.t("emptyStates.showDetails"),
                        s.t("emptyStates.hideDetails"),
                    );
                if has_audio {
                    failed = failed.primary(
                        EmptyAction::new(
                            "retry-retranscribe",
                            s.t("emptyStates.tryAgain"),
                            Workspace::ws_click(&ws, move |s, _, cx| s.retranscribe(&retry_id, cx)),
                        )
                        .retry(busy),
                    );
                }
                Some(failed.into_any_element())
            } else if text.trim().is_empty() {
                let error = empty_transcript_error(lang, r.error_code.as_deref());
                let mut empty = s
                    .empty_state(
                        "history-empty-transcript",
                        EmptySize::Page,
                        EmptyKind::FirstUse,
                        error.unwrap_or_else(|| s.t("quickNote.noTranscript")),
                    )
                    .description(s.t(if has_audio {
                        "history.audioRetranscribeHint"
                    } else {
                        "history.audioUnavailableHint"
                    }))
                    .icon("mic");
                if has_audio {
                    let retry_id = r.id.clone();
                    empty = empty.primary(EmptyAction::new(
                        "empty-retranscribe",
                        s.t("history.retranscribe"),
                        Workspace::ws_click(&ws, move |s, _, cx| s.retranscribe(&retry_id, cx)),
                    ));
                }
                Some(empty.into_any_element())
            } else {
                None
            };
        let copy_key = format!("history-doc:{}:{}", r.id, tab as usize);
        let copy_status = s.copy_status(&copy_key);
        let copied_hint = s.t("common.copied");
        let failed_hint = s.t("insertFallbackCard.copyFailed");
        let document_surface = s.history.document.clone();
        let mut body = col()
            .text_size(dp(13.5))
            .line_height(dp(22.5))
            .gap(dp(16.))
            .p(dp(16.));
        if let Some(el) = empty_or_error_el {
            body = body.child(el);
        } else {
            let key = SharedString::from(format!("entry-{}-{}", r.id, tab as usize));
            let document = if let Some(escaped) = cached_html {
                TextView::html(key, escaped, w, cx)
            } else {
                TextView::markdown(key, text.clone(), w, cx)
            };
            body = body
                .font_family(p.fonts.body)
                .child(document.selectable(true));
        }
        if let Some(mats) = materials_el {
            body = body.child(mats);
        }
        let content = document_surface.show(
            (&r.id, tab),
            crate::motion::Effect::Section(tab_dir),
            OverlayScroll::new("detail-content", p, body)
                .track_scroll(&content_scroll)
                .flex_1(),
            w,
        );
        let copy = copy_icon_feedback(
            p,
            "copy-result",
            copy_status,
            copy_hint,
            copied_hint,
            failed_hint,
        )
        .rounded(radius::sm())
        .when_else(
            text.trim().is_empty(),
            |d| d.opacity(0.35).cursor_default(),
            |d| {
                d.on_press(Workspace::ws_click(&ws, move |s, _, cx| {
                    s.copy_for_key_quiet(copy_key.clone(), copy_text.to_string(), cx)
                }))
            },
        );
        document_panel(p, controls, content, copy).size_full()
    }
}

#[derive(Clone, Copy)]
enum Action {
    Play,
    Export,
    Transcribe,
    Polish,
    Learn,
    Directory,
    Reset,
}

impl Workspace {
    fn recording_menu(&self, r: &DictationSession, audio: bool, cx: &Context<Self>) -> AnyElement {
        let id = r.id.clone();
        let notes = self.page == Page::QuickNote;
        let busy = self.history.pending.is_some();
        let mut menu = Vec::new();
        if audio {
            menu.push(MenuEntry::new(
                Action::Play,
                "play",
                self.t("history.playRecording"),
            ));
            menu.push(MenuEntry::new(
                Action::Export,
                "download",
                self.t("history.exportRecording"),
            ));
            menu.push(
                MenuEntry::new(
                    Action::Transcribe,
                    "refresh",
                    self.t("history.retranscribe"),
                )
                .divider(true)
                .disabled(busy),
            );
        }
        if r.error_code.as_deref() != Some("qaSession") {
            menu.push(
                MenuEntry::new(Action::Polish, "sparkle", self.t("history.repolish.title"))
                    .disabled(busy || (original_transcript(r).is_empty() && !notes)),
            );
        }
        if !notes
            && r.source == HistorySource::Voice
            && r.error_code.is_none()
            && !r.translation_active
            && r.polish_source.as_deref() != Some("translation")
            && !r.final_text.trim().is_empty()
            && (self.prefs.expression_learning_enabled || self.prefs.vocabulary_learning_enabled)
        {
            menu.push(MenuEntry::new(
                Action::Learn,
                "pencil",
                self.t("historyLearning.title"),
            ));
        }
        if notes {
            let configured = !self.prefs.quick_note_export_directory.is_empty();
            menu.push(
                MenuEntry::new(
                    Action::Directory,
                    "folder",
                    self.t(if configured {
                        "history.changeSaveDirectory"
                    } else {
                        "history.saveDirectory"
                    }),
                )
                .divider(true),
            );
            if configured {
                menu.push(MenuEntry::new(
                    Action::Reset,
                    "x",
                    self.t("history.resetSaveDirectory"),
                ));
            }
        }
        if menu.is_empty() {
            return div().into_any_element();
        }
        self.action_menu(
            "recording-actions",
            self.t("history.actionMenu"),
            menu,
            cx,
            move |s, action, w, cx| {
                if s.selected.as_ref() != Some(&id) {
                    return;
                }
                match action {
                    Action::Play => s.toggle_playback(&id, cx),
                    Action::Export => s.export_audio(&id, notes, cx),
                    Action::Transcribe => s.retranscribe(&id, cx),
                    Action::Learn => s.learn(&id, w, cx),
                    Action::Directory => s.select_recording_directory(cx),
                    Action::Reset => s.edit("/quickNoteExportDirectory", "", cx),
                    Action::Polish => {
                        let original = s
                            .records
                            .iter()
                            .find(|v| v.id == id)
                            .and_then(|v| v.style_pack_id.as_ref());
                        let enabled = || s.styles.iter().filter(|pack| pack.enabled);
                        let pack = enabled()
                            .find(|pack| Some(&pack.id) == original)
                            .or_else(|| {
                                enabled().find(|pack| pack.id == s.prefs.active_style_pack_id)
                            })
                            .or_else(|| enabled().next())
                            .map(|p| p.id.clone())
                            .unwrap_or_default();
                        s.history.polish.get_or_insert_with(|| Polishing {
                            pack,
                            ..Default::default()
                        });
                        s.history.tab = Tab::Polish;
                        s.history.content.set_offset(Point::default());
                        cx.notify()
                    }
                }
            },
        )
    }

    fn pipeline_step(
        &self,
        asr: bool,
        provider: &Option<String>,
        model: &Option<String>,
        ms: Option<u64>,
        w: &Window,
    ) -> Option<Stateful<Div>> {
        if provider.is_none() && model.is_none() && ms.is_none() {
            return None;
        }
        let p = self.p;
        let title = self.t(if asr {
            "history.stepAsr"
        } else {
            "history.stepPolish"
        });
        let (prefix, model) = pipeline_identity(provider.as_deref(), model.as_deref());
        let time = ms.map(|n| {
            if n < 1000 {
                self.lang
                    .fmt("common.durationMillis", &[("value", self.lang.number(n))])
            } else {
                self.lang.duration(n)
            }
        });
        let text_width = |text: &SharedString, size| {
            p.text_width(w, text.clone(), size, FontWeight::NORMAL)
                .ceil()
        };
        let natural_width = 24.
            + 8.
            + text_width(&title, 11.5)
            + prefix.as_ref().map_or(0., |name| text_width(name, 11.5))
            + text_width(&model, 11.5)
            + time.as_ref().map_or(0., |time| 8. + text_width(time, 11.))
            + 4.;
        Some(
            row()
                .id(if asr { "asr-chip" } else { "polish-chip" })
                .px(dp(12.))
                .py(dp(4.))
                .min_h(dp(26.))
                .gap(dp(8.))
                .flex_grow()
                .flex_basis(dp(natural_width))
                .min_w_0()
                .child(
                    label(title, 11.5, p.muted)
                        .flex_shrink_0()
                        .when(asr, |d| d.hover_label(self.t("history.stepAsrHint"))),
                )
                .child(
                    row()
                        .flex_1()
                        .min_w_0()
                        .when_some(prefix, |d, provider| {
                            d.child(
                                p.truncated(provider, 11.5, FontWeight::NORMAL, p.text)
                                    .flex_shrink()
                                    .min_w_0(),
                            )
                        })
                        .child(
                            SemanticText::model(model)
                                .label(p, 11.5, FontWeight::NORMAL, p.text)
                                .flex_1()
                                .min_w(dp(24.)),
                        ),
                )
                .when_some(time, |d, v| {
                    d.child(p.numeric(v, 11., p.muted).flex_shrink_0())
                }),
        )
    }
    fn history_doc_cache_key(
        &self,
        r: &DictationSession,
        tab: Tab,
        has_audio: bool,
    ) -> (u64, bool) {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        self.history.snapshot_generation.hash(&mut h);
        r.id.hash(&mut h);
        record_content_hash(r).hash(&mut h);
        r.error_code.hash(&mut h);
        r.provider_failure
            .map(|failure| failure.as_str())
            .hash(&mut h);
        r.style_pack_id.hash(&mut h);
        tab.hash(&mut h);
        has_audio.hash(&mut h);
        self.copied.hash(&mut h);
        self.copy_feedback_fingerprint().hash(&mut h);
        self.history.polish.is_some().hash(&mut h);
        if let Some(polish) = &self.history.polish {
            polish.pack.hash(&mut h);
            polish.error.hash(&mut h);
            polish.results.len().hash(&mut h);
            for res in &polish.results {
                res.pack.hash(&mut h);
                res.title.hash(&mut h);
                res.text.hash(&mut h);
            }
        }
        self.history.recognition.hash(&mut h);
        self.history.pending.map(|p| p as u8).hash(&mut h);
        self.history.materials_revision.hash(&mut h);
        self.lang.code.hash(&mut h);
        self.p.dark.hash(&mut h);
        self.p.scrollbar_visibility.hash(&mut h);
        self.p.fonts.body.hash(&mut h);
        self.p.fonts.ui.hash(&mut h);
        self.size.width.to_bits().hash(&mut h);
        self.size.height.to_bits().hash(&mut h);
        let animating = self.history.document.is_animating();
        (h.finish(), animating)
    }

    pub(super) fn history_detail(
        &mut self,
        record_index: usize,
        narrow: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.p;
        let r = self.records[record_index].clone();
        let id = &r.id;
        let style = self.history_style(&r);
        let mut status_badges = history_status_badges(&r, self.lang, p);
        if status_badges.is_empty()
            && r.source == HistorySource::Voice
            && !r.final_text.trim().is_empty()
        {
            use openless_core::HistoryInsertStatus;
            let label = match r.insert_status {
                HistoryInsertStatus::Inserted => Some("history.inserted"),
                HistoryInsertStatus::CopiedFallback => Some("common.copied"),
                _ => None,
            };
            if let Some(label) = label {
                status_badges.push((self.t(label), p.subtle, p.blue, None));
            }
        }
        let fallback_notice = (!r.final_text.trim().is_empty())
            .then_some(r.error_code.as_deref())
            .flatten()
            .and_then(|code| match code {
                "llmNotConfigured" => {
                    let amber = p.amber_fg();
                    Some(
                        row()
                            .flex_shrink_0()
                            .gap(dp(10.))
                            .px(dp(12.))
                            .py(dp(8.))
                            .rounded(radius::inner(radius::CARD, 12.))
                            .bg(p.amber_bg())
                            .child(icon("info", 14., amber))
                            .child(
                                paragraph(
                                    self.t("history.failedHint.llmNotConfigured"),
                                    12.,
                                    p.text,
                                )
                                .flex_1(),
                            )
                            .child(
                                p.button(
                                    "history-configure-llm",
                                    self.t("capsule.styleSwitchConfigureLlm"),
                                )
                                .on_press(
                                    self.click(cx, |s, _, cx| {
                                        s.open_settings("services", "llm", cx)
                                    }),
                                ),
                            ),
                    )
                }
                "polishFailed" if !original_transcript(&r).is_empty() => {
                    let amber = p.amber_fg();
                    let repolish_id = r.id.clone();
                    Some(
                        row()
                            .flex_shrink_0()
                            .gap(dp(10.))
                            .px(dp(12.))
                            .py(dp(8.))
                            .rounded(radius::inner(radius::CARD, 12.))
                            .bg(p.amber_bg())
                            .child(icon("alert", 14., amber))
                            .child(
                                paragraph(super::polish_failure_hint(&r, self.lang), 12., p.text)
                                    .flex_1(),
                            )
                            .child(
                                p.button("history-retry-polish", self.t("history.repolish.title"))
                                    .on_press(self.click(cx, move |s, _, cx| {
                                        let original = s
                                            .records
                                            .iter()
                                            .find(|v| v.id == repolish_id)
                                            .and_then(|v| v.style_pack_id.as_ref());
                                        let enabled =
                                            || s.styles.iter().filter(|pack| pack.enabled);
                                        let pack = enabled()
                                            .find(|pack| Some(&pack.id) == original)
                                            .or_else(|| {
                                                enabled().find(|pack| {
                                                    pack.id == s.prefs.active_style_pack_id
                                                })
                                            })
                                            .or_else(|| enabled().next())
                                            .map(|p| p.id.clone())
                                            .unwrap_or_default();
                                        s.history.polish.get_or_insert_with(|| Polishing {
                                            pack,
                                            ..Default::default()
                                        });
                                        s.history.tab = Tab::Polish;
                                        s.history.content.set_offset(Point::default());
                                        cx.notify();
                                    })),
                            ),
                    )
                }
                _ => None,
            });
        let has_audio = r.has_audio_recording == Some(true) && !self.history.audio_missing;
        let meta =
            row()
                .gap(dp(10.))
                .flex_wrap()
                .flex_1()
                .when(narrow, |d| {
                    d.child(
                        p.control("hist-back")
                            .named(self.t("history.backToList"))
                            .h(dp(32.))
                            .px(dp(8.))
                            .gap(dp(4.))
                            .child(icon("chevLeft", 14., p.text))
                            .child(self.t("history.backToList"))
                            .on_press(self.click(cx, |s, _, cx| {
                                s.show_history_list();
                                cx.notify()
                            })),
                    )
                    .child(div().w(px(1.)).h(dp(16.)).bg(p.hairline()))
                })
                .child(p.numeric(self.history_stamp(&r), 13., p.secondary))
                .child(
                    p.badge(style.clone())
                        .max_w(dp(180.))
                        .min_w_0()
                        .truncate()
                        .hover_if_truncated_inset(p, 11., FontWeight::NORMAL, 16., style.clone()),
                )
                .children(status_badges.into_iter().enumerate().map(
                    |(idx, (text, bg, fg, hint))| {
                        let badge = div()
                            .id(("history-detail-status-badge", idx))
                            .child(p.badge(text).bg(bg).text_color(fg));
                        badge.when_some(hint, |el, tip| el.hover_label(tip))
                    },
                ))
                .when(r.pipeline_mode.as_deref() == Some("multimodal"), |d| {
                    d.child(
                        p.badge(self.t("history.multimodalPipeline"))
                            .bg(p.subtle)
                            .text_color(p.blue),
                    )
                })
                .child(
                    p.numeric(
                        self.lang.fmt(
                            "history.recorded",
                            &[(
                                "duration",
                                self.lang
                                    .duration(r.duration_ms.unwrap_or_default())
                                    .to_string(),
                            )],
                        ),
                        11.5,
                        p.muted,
                    ),
                );
        let delete = p.tool("delete-record", "trash", self.t("common.delete"));
        let delete = if self.history.pending.is_some() || self.history.removed.is_some() {
            delete.opacity(0.42).cursor_default().into_any_element()
        } else {
            let target = r.id.clone();
            let message = self.t("history.confirmDeleteLocal");
            let title = message
                .split_inclusive(['?', '？'])
                .next()
                .unwrap_or(&message);
            let hint = message[title.len()..].trim();
            let confirm = Popconfirm::new(
                SharedString::from(format!("delete-record-{target}")),
                p,
                delete,
                title.to_owned(),
                self.t("common.delete"),
                self.t("common.cancel"),
                self.click(cx, move |s, _, cx| s.delete_history_record(&target, cx)),
            );
            if hint.is_empty() {
                confirm
            } else {
                confirm.description(hint.to_owned())
            }
            .into_any_element()
        };
        let header = row()
            .px(dp(2.))
            .gap(dp(8.))
            .flex_shrink_0()
            .child(meta)
            .child(delete)
            .child(self.recording_menu(&r, has_audio, cx));
        let asr = self.pipeline_step(true, &r.asr_provider, &r.asr_model, r.asr_ms, w);
        let polish = self.pipeline_step(false, &r.llm_provider, &r.llm_model, r.polish_ms, w);
        let raw_only = is_raw_only_entry(&r);
        let tab = match self.history.tab {
            Tab::Polish if self.history.polish.is_some() => Tab::Polish,
            Tab::Original if !raw_only && !original_transcript(&r).is_empty() => Tab::Original,
            Tab::Recognition
                if self.history.recognition.is_some()
                    || self.history.pending == Some(Pending::Recognition) =>
            {
                Tab::Recognition
            }
            _ => Tab::Result,
        };
        let content: AnyElement = if tab == Tab::Polish {
            let tabs = build_record_tabs(
                self,
                &r,
                style,
                &self.history.recognition,
                self.history.pending,
            );
            let latest = self.history.polish.as_ref().and_then(|v| v.results.first());
            let controls = document_tabs(p, &cx.entity(), tabs, tab);
            let text: SharedString = latest.map(|v| v.text.clone()).unwrap_or_default();
            let body = col()
                .text_size(dp(13.5))
                .line_height(dp(22.5))
                .gap(dp(16.))
                .p(dp(16.))
                .child(self.polish_panel(&r, w, cx));
            let copy_key = format!(
                "history-polish:{id}:{}",
                self.history.polish.as_ref().map_or(0, |p| p.results.len())
            );
            let copy_status = self.copy_status(&copy_key);
            let content = self.history.document.show(
                (id, tab),
                crate::motion::Effect::Section(self.history.tab_dir),
                OverlayScroll::new("detail-content", p, body)
                    .track_scroll(&self.history.content)
                    .flex_1(),
                w,
            );
            let copy = copy_icon_feedback(
                p,
                "copy-result",
                copy_status,
                self.t("common.copy"),
                self.t("common.copied"),
                self.t("insertFallbackCard.copyFailed"),
            )
            .rounded(radius::sm())
            .when_else(
                text.trim().is_empty(),
                |d| d.opacity(0.35).cursor_default(),
                |d| {
                    d.on_press(self.click(cx, move |s, _, cx| {
                        s.copy_for_key_quiet(copy_key.clone(), text.to_string(), cx)
                    }))
                },
            );
            document_panel(p, controls, content, copy)
                .flex_1()
                .into_any_element()
        } else {
            let weak = cx.weak_entity();
            let doc_view = self
                .history
                .doc_view
                .get_or_insert_with(|| {
                    cx.new(|_| HistoryDocumentView {
                        workspace: weak,
                        record_index,
                        tab,
                        has_audio,
                    })
                })
                .clone();
            let mut props_changed = false;
            doc_view.update(cx, |v, _| {
                if v.record_index != record_index || v.tab != tab || v.has_audio != has_audio {
                    v.record_index = record_index;
                    v.tab = tab;
                    v.has_audio = has_audio;
                    props_changed = true;
                }
            });
            let (key, animating) = self.history_doc_cache_key(&r, tab, has_audio);
            if props_changed
                || key != self.history.doc_key
                || animating
                || crate::access::is_active()
            {
                self.history.doc_key = key;
                w.mark_view_dirty_now(doc_view.entity_id());
            }
            let mut doc_style = StyleRefinement {
                flex_grow: Some(1.),
                flex_shrink: Some(1.),
                ..Default::default()
            };
            doc_style.size.width = Some(relative(1.).into());
            doc_style.min_size.height = Some(px(0.).into());
            AnyView::from(doc_view).cached(doc_style).into_any_element()
        };
        let audio_player = has_audio.then(|| self.player_view(id, r.duration_ms, w, cx));
        let learning = self.learning(id, cx);
        p.card()
            .rounded(radius::card())
            .overflow_hidden()
            .flex_1()
            .child(header)
            .child(crate::motion::Disclosure {
                id: "history-audio-slot".into(),
                body: audio_player.map(|player| div().pt(dp(12.)).child(player)),
            })
            .child(crate::motion::Disclosure {
                id: "history-fallback-slot".into(),
                body: fallback_notice.map(|el| div().pt(dp(10.)).child(el)),
            })
            .child(crate::motion::Disclosure {
                id: "history-pipeline-slot".into(),
                body: (asr.is_some() || polish.is_some()).then(|| {
                    div()
                        .flex()
                        .min_w_0()
                        .hover_group("history-pipeline")
                        .flex_wrap()
                        .pt(dp(8.))
                        .flex_shrink_0()
                        .gap(dp(8.))
                        .children(asr)
                        .children(polish)
                }),
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .pt(dp(12.))
                    .child(content),
            )
            .child(crate::motion::Disclosure {
                id: "history-learning-slot".into(),
                body: learning.map(|el| div().pt(dp(12.)).child(el)),
            })
    }
}

impl Workspace {
    fn polish_panel(&self, r: &DictationSession, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        let Some(state) = &self.history.polish else {
            return col();
        };
        if original_transcript(r).is_empty() {
            return col().flex_1().child(
                self.empty_state(
                    "repolish-no-transcript",
                    EmptySize::Page,
                    EmptyKind::FirstUse,
                    self.t("emptyStates.firstUse.repolishNoTranscriptTitle"),
                )
                .description(self.t("quickNote.noTranscript"))
                .icon("sparkles"),
            );
        }
        let mut names = Vec::new();
        let mut ids = Vec::new();
        let mut title = self.t("history.repolish.pickStyle");
        for pack in self.styles.iter().filter(|p| p.enabled) {
            let name = self.style_label(pack);
            let active = pack.id == state.pack;
            if active {
                title = name.clone()
            }
            names.push((name, active));
            ids.push(pack.id.clone())
        }
        let has_packs = !names.is_empty();
        let busy = self.history.pending.is_some();
        let id = r.id.clone();
        let bar = row()
            .flex_wrap()
            .gap(dp(6.))
            .flex_shrink_0()
            .when(has_packs, |d| {
                d.child(
                    self.picker("history-style", title, names, cx, move |s, i, _, cx| {
                        if s.history.pending.is_none()
                            && let Some(state) = &mut s.history.polish
                        {
                            state.pack = ids[i].clone();
                            cx.notify()
                        }
                    }),
                )
            })
            .child(
                p.morph(
                    "generate",
                    p.control("generate")
                        .bg(p.surface)
                        .named(self.t(if busy {
                            "history.repolish.applying"
                        } else {
                            "history.repolish.title"
                        }))
                        .when_else(
                            busy,
                            |d| d.opacity(0.5).cursor_default(),
                            |d| d.on_press(self.click(cx, move |s, _, cx| s.repolish(&id, cx))),
                        ),
                    self.t("history.repolish.title"),
                    p.text,
                )
                .busy(busy),
            )
            .child(
                p.tool("clear-versions", "trash", self.t("history.repolish.clear"))
                    .when_else(
                        busy || state.results.is_empty(),
                        |d| d.opacity(0.35).cursor_default(),
                        |d| {
                            d.on_press(self.click(cx, |s, _, cx| {
                                let record_id = s.selected.clone();
                                if let Some(state) = &mut s.history.polish {
                                    let saved = std::mem::take(&mut state.results);
                                    let cached = record_id
                                        .as_deref()
                                        .and_then(|id| s.history.saved_polishes.remove(id));
                                    let generation = s.history.generation;
                                    if !saved.is_empty() {
                                        s.toast_undo(
                                            s.t("desktop.repolishCleared"),
                                            std::rc::Rc::new(move |s, _, cx| {
                                                if let (Some(id), Some(cached_entries)) =
                                                    (&record_id, &cached)
                                                {
                                                    s.history
                                                        .saved_polishes
                                                        .insert(id.clone(), cached_entries.clone());
                                                }
                                                if s.history.generation == generation
                                                    && let Some(st) = &mut s.history.polish
                                                {
                                                    st.results = saved.clone();
                                                    cx.notify();
                                                }
                                            }),
                                            cx,
                                        );
                                    }
                                    cx.notify()
                                }
                            }))
                        },
                    ),
            );
        let retry_id = r.id.clone();
        let start_id = r.id.clone();
        let error_card = state.error.clone().map(|raw| {
            let offline = crate::error_map::looks_offline(raw.as_ref());
            div().pt(dp(10.)).child(
                self.empty_state(
                    "repolish-failed",
                    EmptySize::Card,
                    EmptyKind::Failed,
                    self.t("emptyStates.failed.repolishTitle"),
                )
                .icon(if offline { "wifi-off" } else { "circle-alert" })
                .primary(
                    EmptyAction::new(
                        "retry-repolish",
                        self.t("emptyStates.tryAgain"),
                        self.click(cx, move |s, _, cx| s.repolish(&retry_id, cx)),
                    )
                    .retry(busy),
                )
                .details(
                    Some(raw),
                    self.t("emptyStates.showDetails"),
                    self.t("emptyStates.hideDetails"),
                ),
            )
        });
        let mut content =
            col()
                .flex_shrink_0()
                .gap(dp(12.))
                .child(
                    col()
                        .flex_shrink_0()
                        .child(bar)
                        .child(crate::motion::Disclosure {
                            id: "repolish-error".into(),
                            body: error_card,
                        }),
                );
        if !has_packs && state.results.is_empty() && state.error.is_none() {
            content = content.child(
                self.empty_state(
                    "repolish-no-packs",
                    EmptySize::Card,
                    EmptyKind::FirstUse,
                    self.t("emptyStates.firstUse.repolishNoPacksTitle"),
                )
                .icon("sparkles")
                .primary(EmptyAction::new(
                    "manage-packs-repolish",
                    self.t("emptyStates.firstUse.repolishManagePacks"),
                    self.click(cx, |s, _, cx| s.go(Page::Styles, cx)),
                )),
            );
        } else if state.results.is_empty() && state.error.is_none() {
            if busy {
                content = content.child(crate::skeleton::detail_lines("repolish-skel", p));
            } else {
                content = content.child(
                    self.empty_state(
                        "repolish-empty",
                        EmptySize::Card,
                        EmptyKind::FirstUse,
                        self.t("emptyStates.firstUse.repolishEmptyTitle"),
                    )
                    .icon("sparkles")
                    .primary(EmptyAction::new(
                        "start-repolish",
                        self.t("history.repolish.title"),
                        self.click(cx, move |s, _, cx| s.repolish(&start_id, cx)),
                    )),
                );
            }
        }
        for (index, result) in state.results.iter().enumerate() {
            let key = state.results.len() - index;
            let title = self.lang.fmt(
                "history.repolish.resultTitle",
                &[("name", result.title.to_string())],
            );
            let copy = result.text.clone();
            content = content.child(
                col()
                    .flex_shrink_0()
                    .rounded(radius::md())
                    .bg(p.card)
                    .gap(dp(8.))
                    .p(dp(12.))
                    .child(
                        row()
                            .gap(dp(8.))
                            .child(
                                p.truncated(title, 13., FontWeight::NORMAL, p.secondary)
                                    .flex_1(),
                            )
                            .when(!copy.is_empty(), |d| {
                                let copy_key = format!("history-version:{}:{key}", r.id);
                                let version_status = self.copy_status(&copy_key);
                                d.child(
                                    copy_icon_feedback(
                                        p,
                                        ("copy-version", key),
                                        version_status,
                                        self.t("common.copy"),
                                        self.t("common.copied"),
                                        self.t("insertFallbackCard.copyFailed"),
                                    )
                                    .rounded(radius::sm())
                                    .on_press(self.click(
                                        cx,
                                        move |s, _, cx| {
                                            s.copy_for_key_quiet(
                                                copy_key.clone(),
                                                copy.to_string(),
                                                cx,
                                            )
                                        },
                                    )),
                                )
                            })
                            .when(
                                r.source == HistorySource::QuickNote
                                    && !result.text.trim().is_empty(),
                                |d| {
                                    d.child(
                                        p.button(
                                            ("apply-version", key),
                                            self.t("quickNote.applyResult"),
                                        )
                                        .when(busy, |d| d.opacity(0.55))
                                        .on_press(
                                            self.click(cx, move |s, _, cx| s.apply_note(index, cx)),
                                        ),
                                    )
                                },
                            ),
                    )
                    .child(
                        TextView::markdown(
                            ("version", key),
                            if result.text.trim().is_empty() {
                                self.t("history.repolish.empty")
                            } else {
                                result.text.clone()
                            },
                            w,
                            cx,
                        )
                        .selectable(true),
                    ),
            );
        }
        content
    }
}

fn copy_icon_feedback(
    p: Palette,
    id: impl Into<ElementId>,
    status: CopyStatus,
    idle_hint: SharedString,
    copied_hint: SharedString,
    failed_hint: SharedString,
) -> Stateful<Div> {
    let (glyph, color, hint) = match status {
        CopyStatus::Idle => ("copy", p.text, idle_hint),
        CopyStatus::Copied => ("check", p.green, copied_hint),
        CopyStatus::Failed => ("x", p.red, failed_hint),
    };
    p.control(id)
        .named(hint.clone())
        .size(dp(30.))
        .child(icon(glyph, 15., color))
        .hover_label(hint)
}

fn record_content_hash(r: &DictationSession) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    (r.source as u8).hash(&mut h);
    (r.insert_status as u8).hash(&mut h);
    r.final_text.hash(&mut h);
    r.raw_transcript.hash(&mut h);
    r.asr_transcript.hash(&mut h);
    r.references.len().hash(&mut h);
    for reference in &r.references {
        reference.sequence.hash(&mut h);
        (reference.kind as u8).hash(&mut h);
        reference.image_index.hash(&mut h);
        reference.name.hash(&mut h);
        reference.text.hash(&mut h);
        reference.url.hash(&mut h);
        reference.stored_file.hash(&mut h);
        reference.rendered_token.hash(&mut h);
        reference.size_bytes.hash(&mut h);
    }
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::{pipeline_identity, record_content_hash};
    use openless_core::{HistoryReference, HistoryReferenceKind, HistorySource};

    #[test]
    fn empty_history_identifies_the_specific_recovery_step() {
        for lang in ["en", "zh-CN", "zh-TW", "fr", "ja", "es", "ko", "de"] {
            let lang = super::Language::new(lang);
            for (code, key) in [
                (
                    "insertTargetChanged",
                    "history.failedHint.insertTargetChanged",
                ),
                ("insertAccessRequired", "desktop.insertBlocked"),
                ("insertClipboardProtected", "desktop.clipboardProtected"),
                ("insertOutcomeUnknown", "desktop.insertUnconfirmed"),
                (
                    "selectionPolishWriteUnconfirmed",
                    "desktop.insertUnconfirmed",
                ),
            ] {
                assert_eq!(
                    super::empty_transcript_error(lang, Some(code)),
                    Some(lang.t(key))
                );
            }
        }
    }

    #[test]
    fn model_truncation_keeps_the_provider_and_its_separator_outside_the_model() {
        let (provider, model) = pipeline_identity(Some("deepseek"), Some("deepseek-chat"));
        assert_eq!(provider, Some("deepseek · ".into()));
        assert_eq!(model.as_str(), "deepseek-chat");
        assert_eq!(
            pipeline_identity(Some("same"), Some("same")),
            (None, "same".into())
        );
        assert_eq!(pipeline_identity(Some(" "), Some("m")), (None, "m".into()));
        assert_eq!(pipeline_identity(Some("p"), None), (None, "p".into()));
    }

    #[test]
    fn result_copy_preserves_the_source_token_and_whitespace() {
        let mut record = super::super::tests::test_session(
            "copy",
            HistorySource::QuickNote,
            " original  ",
            None,
            "  text [source]  ",
        );
        record.references.push(HistoryReference {
            sequence: 1,
            kind: HistoryReferenceKind::Image,
            image_index: Some(1),
            name: None,
            text: None,
            url: None,
            stored_file: None,
            rendered_token: Some("[source]".into()),
            size_bytes: None,
        });
        let displayed = super::display_text(&record, super::Language::new("en")).into();
        assert_eq!(
            super::copy_payload(&record, super::Tab::Result, &displayed).as_ref(),
            "  text [source]  "
        );
        let original = record.raw_transcript.clone().into();
        assert_eq!(
            super::copy_payload(&record, super::Tab::Original, &original),
            original
        );
    }

    #[test]
    fn record_content_hash_detects_same_length_edits_and_reference_changes() {
        let base = super::super::tests::test_session(
            "id-1",
            HistorySource::Voice,
            "abcd",
            Some("wxyz"),
            "1234",
        );
        let base_hash = record_content_hash(&base);

        let mut awaiting_confirmation = base.clone();
        awaiting_confirmation.insert_status = openless_core::HistoryInsertStatus::PasteSent;
        assert_ne!(base_hash, record_content_hash(&awaiting_confirmation));

        let mut same_len_final = base.clone();
        same_len_final.final_text = "1235".to_owned();
        assert_ne!(base_hash, record_content_hash(&same_len_final));

        let mut same_len_raw = base.clone();
        same_len_raw.raw_transcript = "abce".to_owned();
        assert_ne!(base_hash, record_content_hash(&same_len_raw));

        let mut same_len_asr = base.clone();
        same_len_asr.asr_transcript = Some("wxy0".to_owned());
        assert_ne!(base_hash, record_content_hash(&same_len_asr));

        let mut changed_source = base.clone();
        changed_source.source = HistorySource::QuickNote;
        assert_ne!(base_hash, record_content_hash(&changed_source));

        let mut ref_a = base.clone();
        ref_a.references.push(HistoryReference {
            sequence: 1,
            kind: HistoryReferenceKind::Text,
            image_index: None,
            name: None,
            text: Some("aaa".to_owned()),
            url: None,
            stored_file: None,
            rendered_token: None,
            size_bytes: None,
        });
        let mut ref_b = ref_a.clone();
        ref_b.references[0].text = Some("aab".to_owned());
        assert_ne!(record_content_hash(&ref_a), record_content_hash(&ref_b));
    }

    #[test]
    fn raw_only_entry_collapses_only_when_no_distinct_original_exists() {
        let mut raw_pack_edited = super::super::tests::test_session(
            "raw-1",
            HistorySource::Voice,
            "hello",
            None,
            "hello!",
        );
        raw_pack_edited.style_pack_id = Some("builtin.raw".to_owned());
        assert!(!super::is_raw_only_entry(&raw_pack_edited));

        let mut raw_pack_same = super::super::tests::test_session(
            "raw-1b",
            HistorySource::Voice,
            "hello",
            None,
            "hello",
        );
        raw_pack_same.style_pack_id = Some("builtin.raw".to_owned());
        assert!(super::is_raw_only_entry(&raw_pack_same));

        let same_text = super::super::tests::test_session(
            "raw-2",
            HistorySource::Voice,
            "hello",
            None,
            "hello",
        );
        assert!(super::is_raw_only_entry(&same_text));
        for changed in ["    hello", "hello\n", "\thello\n"] {
            let mut formatted = same_text.clone();
            formatted.final_text = changed.into();
            assert!(!super::is_raw_only_entry(&formatted));
        }

        let empty_final =
            super::super::tests::test_session("raw-3", HistorySource::Voice, "hello", None, "   ");
        assert!(super::is_raw_only_entry(&empty_final));

        let polished = super::super::tests::test_session(
            "pol-1",
            HistorySource::Voice,
            "um hello",
            None,
            "Hello.",
        );
        assert!(!super::is_raw_only_entry(&polished));

        let no_raw =
            super::super::tests::test_session("pol-2", HistorySource::Voice, "", None, "Hello.");
        assert!(super::is_raw_only_entry(&no_raw));
    }
}
