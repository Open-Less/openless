use super::*;
use openless_core::asr::hotword_trace;
use std::time::Duration;

#[derive(Default)]
pub(super) struct Diagnostics {
    seconds: Option<u8>,
    result: Option<serde_json::Value>,
    probe_error: Option<SharedString>,
    probe: Option<Task<()>>,
    inspect: Option<Task<()>>,
    owner: Option<String>,
    hotword_error: Option<SharedString>,
    rows: Vec<hotword_trace::Request>,
}
impl Drop for Diagnostics {
    fn drop(&mut self) {
        if let Some(id) = self.owner.take() {
            let _ = hotword_trace::control("stop", &id);
        }
    }
}
impl Workspace {
    pub(crate) fn stop_debug_tools(&mut self) {
        self.settings.advanced.debug = Default::default()
    }
    fn start_probe(&mut self, cx: &mut Context<Self>) {
        let debug = &mut self.settings.advanced.debug;
        if debug.seconds.is_some() {
            return;
        }
        debug.result = None;
        debug.probe_error = None;
        debug.seconds = Some(5);
        let platform = self.desktop.platform.clone();
        debug.probe = Some(cx.spawn(async move |weak, cx| {
            for n in (0..5).rev() {
                Timer::after(Duration::from_secs(1)).await;
                if weak
                    .update(cx, |s, cx| {
                        s.settings.advanced.debug.seconds = Some(n);
                        cx.notify()
                    })
                    .is_err()
                {
                    return;
                }
            }
            let result = tokio::spawn(platform.cursor_context()).await;
            let _ = weak.update(cx, |s, cx| {
                let err_msg = s.t("common.operationFailed");
                let state = &mut s.settings.advanced.debug;
                state.seconds = None;
                match result {
                    Ok(Ok(probe)) => {
                        state.result = Some(probe);
                        state.probe_error = None;
                    }
                    _ => state.probe_error = Some(err_msg),
                }
                cx.notify()
            });
        }));
        cx.notify()
    }
    fn inspect_hotwords(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.settings.advanced.debug;
        if let Some(previous) = state.owner.take() {
            let _ = hotword_trace::control("stop", &previous);
            state.inspect = None;
            state.hotword_error = None;
            state.rows.clear();
            cx.notify();
            return;
        }
        let id = uuid::Uuid::new_v4().to_string();
        if hotword_trace::control("start", &id).is_err() {
            let err = self.t("settings.debug.hotwordError");
            self.settings.advanced.debug.hotword_error = Some(err);
            cx.notify();
            return;
        }
        state.hotword_error = None;
        state.owner = Some(id.clone());
        state.inspect = Some(cx.spawn(async move |weak, cx| {
            loop {
                Timer::after(Duration::from_secs(2)).await;
                let rows = hotword_trace::control("read", &id);
                let done = !matches!(rows, Ok(Some(_)));
                if weak
                    .update(cx, |s, cx| {
                        let debug = &mut s.settings.advanced.debug;
                        if debug.owner.as_deref() != Some(&id) {
                            return;
                        }
                        if done {
                            debug.owner = None;
                        }
                        let rows = rows.ok().flatten().unwrap_or_default();
                        if done
                            || debug.rows.len() != rows.len()
                            || debug.rows.last().map(|r| r.id) != rows.last().map(|r| r.id)
                        {
                            debug.rows = rows;
                            cx.notify()
                        }
                    })
                    .is_err()
                    || done
                {
                    break;
                }
            }
        }));
        cx.notify()
    }
    pub(crate) fn export_diagnostics(&self, cx: &mut Context<Self>) {
        let when = chrono::Utc::now().format("%Y%m%d-%H%M%S");
        let platform = self.desktop.platform.clone();
        self.save_to(format!("openless-{when}.log"), cx, move |path| {
            platform.export_log(&path)
        })
    }
    pub(super) fn startup_report(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let mut card = self
            .group_card("uiRefinement.startup")
            .gap(dp(8.))
            .child(paragraph(self.t("desktop.startupHint"), 13., p.muted));
        let times = crate::startup::times();
        let keys = [
            "desktop.startupStorage",
            "GPUI",
            "desktop.startupWindow",
            "desktop.startupFrame",
            "desktop.startupCore",
            "desktop.startupSnapshot",
        ];
        let max = times.iter().flatten().copied().max().unwrap_or(1).max(1);
        let mut text = String::new();
        for (value, key) in times.into_iter().zip(keys) {
            let name = if key == "GPUI" {
                SharedString::from("GPUI")
            } else {
                self.t(key)
            };
            let formatted = value
                .map(|v| format!("{:.2}\u{00A0}ms", v as f64 / 1000.))
                .unwrap_or_else(|| "—".into());
            text.push_str(&format!("{name}  {formatted}\n"));
            card = card.child(
                row()
                    .gap(dp(14.))
                    .h(dp(39.))
                    .child(label(name, 13., p.ink).w(dp(175.)))
                    .child(
                        div().bg(p.surface).flex_1().h(dp(7.)).rounded_full().child(
                            div()
                                .bg(p.blue)
                                .rounded_full()
                                .h_full()
                                .w(relative(value.unwrap_or_default() as f32 / max as f32)),
                        ),
                    )
                    .child(
                        p.numeric(formatted, 13., p.secondary)
                            .w(dp(112.))
                            .justify_end()
                            .flex_shrink_0(),
                    ),
            )
        }
        card.child(
            row().justify_end().child(
                p.button("copy-timings", self.t("common.copy"))
                    .on_press(self.click(cx, move |s, _, cx| s.copy(text.clone(), cx))),
            ),
        )
    }
    pub(super) fn diagnostics_page(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let v = &self.prefs;
        let debug = &self.settings.advanced.debug;
        let recording = self.switch_control(
            "record-audio",
            self.t("settings.recording.recordAudioForDebugLabel"),
            v.record_audio_for_debug,
            cx,
            |s, on, _, cx| {
                if on && !s.prefs.debug_archive_processed && !s.prefs.debug_archive_raw {
                    s.edit_many(
                        [
                            ("/recordAudioForDebug", true.into()),
                            ("/debugArchiveProcessed", true.into()),
                        ],
                        cx,
                    )
                } else {
                    s.edit("/recordAudioForDebug", on, cx)
                }
            },
        );
        let archive = self.group_card("settings.debug.title").child(self.setting(
            "settings.recording.recordAudioForDebugLabel",
            "settings.recording.recordAudioForDebugDesc",
            recording,
        ));
        let archive_options = v.record_audio_for_debug.then(|| {
            let mut inner = col();
            for (key, name, on, other) in [
                (
                    "/debugArchiveProcessed",
                    "debugArchiveProcessed",
                    v.debug_archive_processed,
                    v.debug_archive_raw,
                ),
                (
                    "/debugArchiveRaw",
                    "debugArchiveRaw",
                    v.debug_archive_raw,
                    v.debug_archive_processed,
                ),
            ] {
                let toggle = self.switch_control(
                    key,
                    self.t(&format!("settings.recording.{name}Label")),
                    on,
                    cx,
                    move |s, value, _, cx| {
                        if !value && !other {
                            s.edit_many(
                                [(key, false.into()), ("/recordAudioForDebug", false.into())],
                                cx,
                            )
                        } else {
                            s.edit(key, value, cx)
                        }
                    },
                );
                inner = inner.child(self.setting(
                    &format!("settings.recording.{name}Label"),
                    &format!("settings.recording.{name}Desc"),
                    toggle,
                ));
            }
            inner
        });
        let archive = archive
            .child(crate::motion::Disclosure {
                id: "debug-archive-options".into(),
                body: archive_options,
            })
            .child(self.number_row(
                "/audioRecordingMaxEntries",
                "settings.recording.audioRecordingMaxEntriesLabel",
                "settings.recording.audioRecordingMaxEntriesDesc",
                v.audio_recording_max_entries.unwrap_or(200),
                1,
                200,
                cx,
            ))
            .child(self.setting(
                "settings.debug.asrRetryCountLabel",
                "settings.debug.asrRetryCountDesc",
                self.select_number(
                    "/asrRetryCount",
                    u32::from(v.asr_retry_count.min(5)),
                    (0..=5u32)
                        .map(|n| {
                            (
                                n.into(),
                                if n == 0 {
                                    self.t("desktop.asrRetryOff")
                                } else {
                                    self.lang.count("desktop.asrRetryTimes", n)
                                },
                            )
                        })
                        .collect(),
                    cx,
                ),
            ));
        let countdown = debug
            .seconds
            .map(|n| {
                self.lang.fmt(
                    "settings.debug.cursorProbeCountdown",
                    &[("n", n.to_string())],
                )
            })
            .unwrap_or_else(|| self.t("settings.debug.cursorProbeBtn"));
        let probe_report = debug
            .result
            .as_ref()
            .map(|probe| {
                let status = probe["status"].as_str().unwrap_or("—");
                let app = probe["appName"].as_str().unwrap_or("—");
                let reason = probe["reason"].as_str().unwrap_or("");
                let ms = probe["elapsedMs"].as_u64().unwrap_or_default();
                let mut report = col()
                    .bg(p.surface)
                    .rounded(radius::inner(radius::CARD, 16.))
                    .p(dp(12.))
                    .gap(dp(8.))
                    .child(p.numeric(
                        format!("{app} · {status} {reason} · {ms}\u{00A0}ms"),
                        12.,
                        p.muted,
                    ));
                if let Some(content) = probe["window"]["text"].as_str() {
                    let offset = probe["window"]["cursor"].as_u64().unwrap_or(0) as usize;
                    let left = content.chars().take(offset).collect::<String>();
                    let right = &content[left.len()..];
                    let text = format!("{left}⟦{}⟧{right}", self.t("settings.debug.cursorLabel"));
                    report = report.child(paragraph(text, 13., p.ink));
                }
                report
            })
            .or_else(|| {
                debug.probe_error.clone().map(|err| {
                    col()
                        .bg(p.red.opacity(0.08))
                        .rounded(radius::inner(radius::CARD, 16.))
                        .p(dp(12.))
                        .child(paragraph(err, 13., p.red))
                })
            });
        let running = debug.owner.is_some();
        let hotword_label = self.t(if running {
            "settings.debug.hotwordStop"
        } else {
            "settings.debug.hotwordStart"
        });
        let hotword_body = if let Some(err) = debug.hotword_error.clone() {
            Some(
                col()
                    .w_full()
                    .bg(p.red.opacity(0.08))
                    .rounded(radius::inner(radius::CARD, 16.))
                    .p(dp(12.))
                    .child(paragraph(err, 13., p.red)),
            )
        } else {
            (running || !debug.rows.is_empty()).then(|| {
                let mut list = col().w_full().gap(dp(8.));
                if running && debug.rows.is_empty() {
                    list = list.child(self.empty_state(
                        "hotword-waiting",
                        EmptySize::Row,
                        EmptyKind::FirstUse,
                        self.t("emptyStates.firstUse.hotwordWaitingTitle"),
                    ));
                }
                for entry in &debug.rows {
                    let candidates = self.lang.fmt(
                        "settings.debug.hotwordCandidates",
                        &[("n", entry.candidates.to_string())],
                    );
                    list = list.child(
                        col()
                            .gap(dp(8.))
                            .bg(p.surface)
                            .p(dp(12.))
                            .rounded(radius::inner(radius::CARD, 16.))
                            .flex_shrink_0()
                            .child(
                                p.numeric(format!("{} · {candidates}", entry.provider), 13., p.ink)
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .when(entry.fields.is_empty(), |d| {
                                d.child(paragraph(
                                    self.t("settings.debug.hotwordNone"),
                                    12.,
                                    p.muted,
                                ))
                            })
                            .children(entry.fields.iter().map(|field| {
                                paragraph(
                                    format!(
                                        "{} ({})  {}",
                                        field.name,
                                        field.count,
                                        field.words.join(", ")
                                    ),
                                    12.,
                                    p.text,
                                )
                            })),
                    );
                }
                list.pb(dp(4.))
            })
        };
        let mut card = self
            .group_card("")
            .child(self.setting(
                "settings.debug.cursorProbeLabel",
                "settings.debug.cursorProbeDesc",
                p.morph(
                    "probe-morph",
                    p.control("probe")
                        .bg(p.surface)
                        .named(countdown.clone())
                        .on_press(self.click(cx, |s, _, cx| {
                            if s.settings.advanced.debug.seconds.is_some() {
                                let state = &mut s.settings.advanced.debug;
                                state.seconds = None;
                                state.probe = None;
                                cx.notify();
                            } else {
                                s.start_probe(cx)
                            }
                        })),
                    countdown,
                    p.text,
                ),
            ))
            .child(crate::motion::Disclosure {
                id: "debug-probe-report".into(),
                body: probe_report,
            })
            .child(self.setting(
                "settings.debug.hotwordLabel",
                "settings.debug.hotwordDesc",
                p.morph(
                    "inspect-hotwords-morph",
                    p.control("inspect-hotwords")
                        .bg(p.surface)
                        .named(hotword_label.clone())
                        .on_press(self.click(cx, |s, _, cx| s.inspect_hotwords(cx))),
                    hotword_label,
                    p.text,
                ),
            ))
            .child(crate::motion::Disclosure {
                id: "debug-hotword-body".into(),
                body: hotword_body,
            });
        let shortcut = if cfg!(target_os = "macos") {
            "⌘⇧M"
        } else {
            "Ctrl+Shift+M"
        };
        card = card
            .child(self.setting_label(
                "Motion tuning",
                shortcut,
                self.switch_control(
                    "motion-tuning",
                    "Motion tuning".into(),
                    self.tuning.open,
                    cx,
                    |s, on, _, cx| {
                        s.tuning.open = on;
                        cx.notify();
                    },
                ),
            ))
            .child(self.setting(
                "modal.about.exportErrorLog",
                "modal.about.exportErrorLogDesc",
                p.button("export-log", self.t("modal.about.exportErrorLogBtn"))
                    .on_press(self.click(cx, |s, _, cx| s.export_diagnostics(cx))),
            ));
        col().gap(dp(14.)).child(archive).child(card)
    }
}
