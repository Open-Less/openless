use crate::{capsule::Preview, shell::Workspace, widgets::*};
use gpui::{prelude::*, *};
use openless_core::shared_types::{
    HotkeyMode, LinuxInsertionBackend, PasteShortcut, WindowsInsertionMode,
};
use openless_core::normalize_linux_insertion_backend_priority;
use serde_json::json;

/// Drag payload for the Linux insertion-backend priority rows (right-handle
/// drag, same pattern as DSP processing order). Dropping on a gap strip
/// inserts the dragged backend at that gap; the strip highlights as a
/// horizontal insertion line while dragging over it.
#[derive(Clone)]
struct BackendDrag {
    index: usize,
    name: SharedString,
    p: Palette,
}
impl Render for BackendDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        row()
            .rounded(dp(14.))
            .shadow_lg()
            .bg(self.p.bg)
            .px(dp(19.))
            .py(dp(12.))
            .gap(dp(9.))
            .child(icon("chevLR", 15., self.p.muted))
            .child(label(self.name.clone(), 14., self.p.ink))
    }
}

fn linux_backend_label(backend: LinuxInsertionBackend, workspace: &Workspace) -> SharedString {
    workspace.t(match backend {
        LinuxInsertionBackend::Fcitx5 => "desktop.linuxBackendFcitx5",
        LinuxInsertionBackend::RemoteDesktop => "desktop.linuxBackendRemoteDesktop",
        LinuxInsertionBackend::AtSpi => "desktop.linuxBackendAtSpi",
        LinuxInsertionBackend::Ibus => "desktop.linuxBackendIbus",
        LinuxInsertionBackend::SyntheticCtrlV => "desktop.linuxBackendSyntheticCtrlV",
    })
}

impl Workspace {
    pub(super) fn general_settings(
        &mut self,
        id: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        match id {
            "phone" => self.remote_page(cx),
            "textInput" => self.text_settings(cx),
            "capsule" => self.capsule_settings(cx),
            "translation" => {
                let count = self
                    .prefs
                    .translation_shift_tap_count
                    .map(|n| n.get())
                    .unwrap_or(1);
                let mut counts = vec![1, 2, 3, count];
                counts.sort_unstable();
                counts.dedup();
                self.group_card("shiftTranslation.title")
                    .child(
                        self.setting(
                            "shiftTranslation.count",
                            "",
                            self.select_number(
                                "/translationShiftTapCount",
                                count,
                                counts
                                    .into_iter()
                                    .map(|n| {
                                        (n.into(), self.lang.count("shiftTranslation.times", n))
                                    })
                                    .collect(),
                                cx,
                            ),
                        ),
                    )
                    .child(paragraph(
                        self.t("shiftTranslation.scope"),
                        13.,
                        self.p.muted,
                    ))
            }
            _ => self.recording_page(cx),
        }
    }
    fn capsule_settings(&mut self, cx: &mut Context<Self>) -> Div {
        let v = &self.prefs;
        let preview = self
            .settings
            .preview
            .get_or_insert_with(|| cx.new(|_| Preview::new()))
            .clone();
        let display = if cfg!(windows) {
            &[
                (
                    "cursorScreen",
                    "settings.recording.capsuleDisplayCursorScreen",
                ),
                (
                    "primaryScreen",
                    "settings.recording.capsuleDisplayPrimaryScreen",
                ),
                (
                    "foregroundWindowScreen",
                    "settings.recording.capsuleDisplayForegroundWindowScreen",
                ),
                ("allScreens", "settings.recording.capsuleDisplayAllScreens"),
            ][..]
        } else {
            &[
                (
                    "cursorScreen",
                    "settings.recording.capsuleDisplayCursorScreen",
                ),
                ("allScreens", "settings.recording.capsuleDisplayAllScreens"),
            ][..]
        };
        self.group_card("")
            .child(self.switch_row(
                "/showCapsule",
                "settings.recording.capsuleLabel",
                "settings.recording.capsuleDesc",
                v.show_capsule,
                cx,
            ))
            .when(!cfg!(target_os = "linux"), |d| {
                d.child(self.option_row(
                    "/capsuleDisplayMode",
                    "settings.recording.capsuleDisplayModeLabel",
                    "settings.recording.capsuleDisplayModeDesc",
                    crate::capsule::display_mode(v),
                    display,
                    cx,
                ))
            })
            .child(
                self.setting(
                    "desktop.capsulePreviewTitle",
                    "",
                    row()
                        .id("capsule-preview")
                        .max_w_full()
                        .named(self.t("desktop.capsulePreview"))
                        .cursor_pointer()
                        .hover_label(self.t("desktop.capsulePreview"))
                        .child(preview)
                        .on_press(self.click(cx, |s, _, cx| s.preview_capsule(cx))),
                ),
            )
            .child(self.switch_row(
                "/capsuleTranscriptEnabled",
                "settings.recording.capsuleTranscriptLabel",
                "settings.recording.capsuleTranscriptDesc",
                v.capsule_transcript_enabled,
                cx,
            ))
            .when(v.capsule_transcript_enabled, |d| {
                d.child(
                    self.setting(
                        "settings.recording.capsuleTranscriptFontSize",
                        "",
                        self.select_number(
                            "/capsuleTranscriptFontSize",
                            v.capsule_transcript_font_size,
                            [12, 14, 16, 18, 20]
                                .into_iter()
                                .map(|n| (n.into(), format!("{n}px").into()))
                                .collect(),
                            cx,
                        ),
                    ),
                )
            })
    }
    fn recording_page(&self, cx: &Context<Self>) -> Div {
        let v = &self.prefs;
        let p = self.p;
        let shortcut = self.lang.shortcut(&v.dictation_hotkey);
        let segments = p.segments();
        let mode = segments.track().children(
            [
                (
                    "toggle",
                    "settings.recording.modeToggle",
                    HotkeyMode::Toggle,
                ),
                ("hold", "settings.recording.modeHold", HotkeyMode::Hold),
                ("auto", "settings.recording.modeAuto", HotkeyMode::Auto),
            ]
            .into_iter()
            .map(|(id, key, mode)| {
                segments
                    .item(key, self.t(key), mode == v.hotkey.mode)
                    .on_press(self.click(cx, move |s, _, cx| s.edit("/hotkey/mode", id, cx)))
            }),
        );
        let capture = self
            .group_card("settings.recording.captureGroupTitle")
            .child(
                self.setting(
                    "settings.recording.hotkeyLabel",
                    if cfg!(windows) {
                        ""
                    } else {
                        "settings.recording.mouseSideHint"
                    },
                    p.button("record-hotkey", shortcut)
                        .on_press(self.click(cx, |s, w, cx| {
                            s.capture_binding(super::shortcuts::Command::Record, w, cx)
                        })),
                ),
            )
            .child(self.setting(
                "settings.recording.modeLabel",
                "settings.recording.modeDesc",
                mode,
            ))
            .when(v.hotkey.mode == HotkeyMode::Toggle, |d| {
                d.child(self.switch_row(
                    "/silenceAutoStopEnabled",
                    "settings.recording.silenceAutoStopLabel",
                    "settings.recording.silenceAutoStopDesc",
                    v.silence_auto_stop_enabled,
                    cx,
                ))
                .when(v.silence_auto_stop_enabled, |d| {
                    d.child(
                        self.setting(
                            "settings.recording.silenceAutoStopSecondsLabel",
                            "",
                            self.select_number(
                                "/silenceAutoStopSeconds",
                                v.silence_auto_stop_seconds,
                                [1f32, 1.5, 2., 3., 4., 5.]
                                    .into_iter()
                                    .map(|n| {
                                        (
                                            n.into(),
                                            self.lang.fmt(
                                                "settings.recording.silenceAutoStopSecondsValue",
                                                &[("value", n.to_string())],
                                            ),
                                        )
                                    })
                                    .collect(),
                                cx,
                            ),
                        ),
                    )
                })
            })
            .child(self.microphone_row(cx));
        let recognition = self
            .group_card("settings.recording.recognitionGroupTitle")
            .child(self.switch_row(
                "/stableTranscriptionEnabled",
                "settings.recording.stableTranscriptionLabel",
                "settings.recording.stableTranscriptionDesc",
                v.stable_transcription_enabled,
                cx,
            ))
            .when(!cfg!(target_os = "macos"), |d| {
                d.child(self.switch_row(
                    "/lowLatencyDictationEnabled",
                    "settings.recording.lowLatencyDictationLabel",
                    if cfg!(target_os = "linux") {
                        "settings.recording.linuxEarlyCaptureDesc"
                    } else {
                        "settings.recording.lowLatencyDictationDesc"
                    },
                    v.low_latency_dictation_enabled,
                    cx,
                ))
            })
            .when(cfg!(any(windows, target_os = "linux")), |d| {
                d.child(self.switch_row(
                    "/voiceActivationEnabled",
                    "settings.recording.voiceActivationLabel",
                    if cfg!(target_os = "linux") {
                        "settings.recording.voiceActivationLinuxDesc"
                    } else {
                        "settings.recording.voiceActivationDesc"
                    },
                    v.voice_activation_enabled,
                    cx,
                ))
                .when(v.voice_activation_enabled, |d| {
                    d.child(self.voice_activation_settings(cx))
                })
            })
            .child(self.switch_row(
                "/muteDuringRecording",
                "settings.recording.muteDuringRecordingLabel",
                "settings.recording.muteDuringRecordingDesc",
                v.mute_during_recording,
                cx,
            ))
            .child(
                self.setting(
                    "settings.recording.audioCueLabel",
                    "settings.recording.audioCueDesc",
                    row()
                        .gap(dp(12.))
                        .child(
                            p.button("sound", self.t("settings.recording.audioCuePreview"))
                                .on_press(
                                    self.click(cx, |s, _, _| s.desktop.platform.preview_cue()),
                                ),
                        )
                        .child(self.switch_control(
                            "/audioCueOnRecord",
                            self.t("settings.recording.audioCueLabel"),
                            v.audio_cue_on_record,
                            cx,
                            |s, value, _, cx| s.edit("/audioCueOnRecord", value, cx),
                        )),
                ),
            );
        col().gap(dp(14.)).child(capture).child(recognition)
    }
    fn voice_activation_settings(&self, cx: &Context<Self>) -> Div {
        let v = &self.prefs;
        col()
            .bg(self.p.surface)
            .p(dp(13.))
            .rounded(dp(13.))
            .flex_shrink_0()
            .child(paragraph(
                self.t("settings.recording.voiceActivationLocalOnly"),
                12.,
                self.p.muted,
            ))
            .child(self.switch_row(
                "/voiceActivationHotkeyLinked",
                "settings.recording.voiceActivationHotkeyLinked",
                "settings.recording.voiceActivationHotkeyLinkedDesc",
                v.voice_activation_hotkey_linked,
                cx,
            ))
            .child(self.switch_row(
                "/voiceActivationWakeEnabled",
                "settings.recording.voiceActivationWakeEnabled",
                "",
                v.voice_activation_wake_enabled,
                cx,
            ))
            .when(v.voice_activation_wake_enabled, |d| {
                d.child(self.string_row(
                    "/voiceActivationWakePhrase",
                    "settings.recording.voiceActivationWakePhrase",
                    "",
                    &v.voice_activation_wake_phrase,
                    1,
                    cx,
                ))
            })
            .child(self.switch_row(
                "/voiceActivationFinishEnabled",
                "settings.recording.voiceActivationFinishEnabled",
                "",
                v.voice_activation_finish_enabled,
                cx,
            ))
            .when(v.voice_activation_finish_enabled, |d| {
                d.child(self.string_row(
                    "/voiceActivationFinishPhrase",
                    "settings.recording.voiceActivationFinishPhrase",
                    "",
                    &v.voice_activation_finish_phrase,
                    1,
                    cx,
                ))
            })
            .child(self.switch_row(
                "/voiceActivationTimeoutEnabled",
                "settings.recording.voiceActivationTimeoutEnabled",
                "",
                v.voice_activation_timeout_enabled,
                cx,
            ))
            .when(v.voice_activation_timeout_enabled, |d| {
                d.child(self.number_row(
                    "/voiceActivationTimeoutSeconds",
                    "settings.recording.voiceActivationTimeoutSeconds",
                    "",
                    v.voice_activation_timeout_seconds,
                    5,
                    300,
                    cx,
                ))
            })
    }

    /// Linux-only 「插入后端优先级」二级展开区: rows are drag-reordered via the
    /// right-hand grip handle; gap strips between rows act as horizontal
    /// insertion lines. Order persists to `/linuxInsertionBackendPriority`
    /// and is executed by `native_insertion.rs` on the next dictation.
    fn linux_backend_priority_settings(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let order = normalize_linux_insertion_backend_priority(
            &self.prefs.linux_insertion_backend_priority,
        );
        let mut card = col()
            .gap(dp(2.))
            .child(paragraph(self.t("desktop.linuxBackendPriorityDesc"), 12., p.muted));
        for gap in 0..=order.len() {
            let gap_p = p;
            card = card.child(
                div()
                    .id(SharedString::from(format!("linux-backend-gap-{gap}")))
                    .relative()
                    .h(px(10.))
                    .w_full()
                    .flex_shrink_0()
                    .drag_over::<BackendDrag>(move |style, _drag, _, _| {
                        style.border_t(px(3.)).border_color(gap_p.blue)
                    })
                    .on_drop(cx.listener(move |s, drag: &BackendDrag, _, cx| {
                        if drag.index == gap || drag.index + 1 == gap {
                            return;
                        }
                        let mut next: Vec<_> = normalize_linux_insertion_backend_priority(
                            &s.prefs.linux_insertion_backend_priority,
                        )
                        .into_iter()
                        .collect();
                        let item = next.remove(drag.index);
                        let target = if drag.index < gap { gap - 1 } else { gap };
                        next.insert(target, item);
                        let ids: Vec<_> = next.iter().map(|b| b.id()).collect();
                        s.edit("/linuxInsertionBackendPriority", json!(ids), cx);
                    })),
            );
            if gap == order.len() {
                break;
            }
            let i = gap;
            let backend = order[i];
            let name = linux_backend_label(backend, self);
            let drag = BackendDrag {
                index: i,
                name: name.clone(),
                p,
            };
            let handle = row()
                .id(SharedString::from(format!("linux-backend-handle-{i}")))
                .size(dp(27.))
                .justify_center()
                .cursor_grab()
                .hover_label(self.t("desktop.linuxBackendReorderHint"))
                .child(icon("grip", 15., p.muted))
                .on_drag(drag, |item, _, _, cx| cx.new(|_| item.clone()));
            card = card.child(
                row()
                    .id(SharedString::from(format!("linux-backend-row-{i}")))
                    .h(dp(40.))
                    .gap(dp(9.))
                    .rounded(dp(10.))
                    .px(dp(6.))
                    .items_center()
                    .child(p.badge((i + 1).to_string()))
                    .child(label(name, 14., p.text).flex_1())
                    .child(handle),
            );
        }
        self.setting("desktop.linuxBackendPriority", "", card)
    }

    fn text_settings(&self, cx: &Context<Self>) -> Div {
        let v = &self.prefs;
        let p = self.p;
        let plain = cfg!(windows) && v.paste_shortcut == PasteShortcut::ShiftInsert;
        let insert = self
            .group_card("settings.recording.insertGroupTitle")
            .child(self.switch_row(
                "/insertAtCurrentCursor",
                "settings.recording.insertAtCurrentCursorLabel",
                "settings.recording.insertAtCurrentCursorDesc",
                v.insert_at_current_cursor,
                cx,
            ))
            .when(!cfg!(target_os = "linux"), |d| {
                d.child(self.switch_row(
                    "/restoreClipboardAfterPaste",
                    "settings.recording.restoreClipboardLabel",
                    "settings.recording.restoreClipboardDesc",
                    v.restore_clipboard_after_paste,
                    cx,
                ))
            })
            .when(cfg!(windows), |d| {
                d.child(if plain {
                    self.setting(
                        "settings.recording.pasteShortcutLabel",
                        "settings.recording.pasteShortcutDesc",
                        p.badge(self.t("settings.recording.pasteShortcutShiftInsert")),
                    )
                } else {
                    self.option_row(
                        "/pasteShortcut",
                        "settings.recording.pasteShortcutLabel",
                        "settings.recording.pasteShortcutDesc",
                        v.paste_shortcut,
                        &[
                            ("ctrlV", "settings.recording.pasteShortcutCtrlV"),
                            ("ctrlShiftV", "settings.recording.pasteShortcutCtrlShiftV"),
                        ],
                        cx,
                    )
                })
            })
            .when(cfg!(windows), |d| {
                let modes = [
                    ("tsf", "settings.recording.windowsInsertionModeTsf"),
                    (
                        "sendInput",
                        "settings.recording.windowsInsertionModeSendInput",
                    ),
                    ("paste", "settings.recording.windowsInsertionModePaste"),
                ];
                let selected = json!(&v.windows_insertion_mode);
                let options = modes
                    .iter()
                    .map(|(value, key)| (self.t(key), selected == *value))
                    .collect::<Vec<_>>();
                let title = options
                    .iter()
                    .find(|e| e.1)
                    .unwrap_or(&options[0])
                    .0
                    .clone();
                let picker =
                    self.picker("insertion-mode", title, options, cx, move |s, i, _, cx| {
                        s.edit_many(
                            [
                                ("/windowsInsertionMode", modes[i].0.into()),
                                ("/windowsSendInputInsertionOnly", (i == 1).into()),
                            ],
                            cx,
                        )
                    });
                d.child(self.setting(
                    "settings.recording.plainTextInsertionLabel",
                    "settings.recording.plainTextInsertionDesc",
                    self.switch_control(
                        "plain",
                        self.t("settings.recording.plainTextInsertionLabel"),
                        plain,
                        cx,
                        |s, on, _, cx| {
                            s.edit(
                                "/pasteShortcut",
                                if on { "shiftInsert" } else { "ctrlV" },
                                cx,
                            )
                        },
                    ),
                ))
                .child(self.setting(
                    "settings.recording.windowsInsertionModeLabel",
                    "settings.recording.windowsInsertionModeDesc",
                    picker,
                ))
                .when(
                    v.windows_insertion_mode == WindowsInsertionMode::SendInput
                        || v.streaming_insert,
                    |d| {
                        d.child(self.option_row(
                            "/windowsSendInputNewlineMode",
                            "settings.recording.windowsSendInputNewlineModeLabel",
                            "settings.recording.windowsSendInputNewlineModeDesc",
                            v.windows_sendinput_newline_mode,
                            &[
                                (
                                    "enter",
                                    "settings.recording.windowsSendInputNewlineModeEnter",
                                ),
                                (
                                    "shiftEnter",
                                    "settings.recording.windowsSendInputNewlineModeShiftEnter",
                                ),
                                ("crLf", "settings.recording.windowsSendInputNewlineModeCrLf"),
                            ],
                            cx,
                        ))
                    },
                )
                .child(self.switch_row(
                    "/allowNonTsfInsertionFallback",
                    "settings.recording.allowNonTsfFallbackLabel",
                    "",
                    v.allow_non_tsf_insertion_fallback,
                    cx,
                ))
            })
            .when(cfg!(target_os = "macos"), |d| {
                d.child(self.option_row(
                    "/macosNewlineMode",
                    "settings.recording.macosNewlineModeLabel",
                    "settings.recording.macosNewlineModeDesc",
                    v.macos_newline_mode,
                    &[
                        ("auto", "settings.recording.macosNewlineModeAuto"),
                        (
                            "shiftReturn",
                            "settings.recording.macosNewlineModeShiftReturn",
                        ),
                        ("lineFeed", "settings.recording.macosNewlineModeLineFeed"),
                        ("return", "settings.recording.macosNewlineModeReturn"),
                    ],
                    cx,
                ))
            })
            .child(self.switch_row(
                "/streamingInsert",
                "settings.advanced.streamingInsertLabel",
                if cfg!(target_os = "linux") {
                    "desktop.linuxStreamingHint"
                } else {
                    ""
                },
                v.streaming_insert,
                cx,
            ))
            .child(self.switch_row(
                "/streamingInsertSaveClipboard",
                "settings.advanced.streamingInsertSaveClipboardLabel",
                "",
                v.streaming_insert_save_clipboard,
                cx,
            ))
            .when(cfg!(target_os = "linux"), |d| {
                d.child(self.linux_backend_priority_settings(cx))
            });
        let startup = self
            .group_card("settings.recording.startupGroupTitle")
            .child(self.switch_row(
                "/launchAtLogin",
                "settings.recording.startupAtBoot",
                "settings.recording.startupAtBootDesc",
                v.launch_at_login,
                cx,
            ))
            .child(self.switch_row(
                "/startMinimized",
                "settings.recording.startMinimizedLabel",
                if cfg!(target_os = "linux") {
                    "settings.recording.startMinimizedDescLinux"
                } else {
                    "settings.recording.startMinimizedDesc"
                },
                v.start_minimized,
                cx,
            ))
            .child(self.switch_row(
                "/autoUpdateCheck",
                "settings.recording.autoUpdateCheckLabel",
                "",
                v.auto_update_check,
                cx,
            ));
        let selection_key = v
            .selection_polish_hotkey
            .as_ref()
            .map(|key| self.lang.shortcut(key).into())
            .unwrap_or_else(|| self.t("uiRefinement.unassigned"));
        col()
            .gap(dp(14.))
            .when(
                self.desktop
                    .core
                    .platform_profile()
                    .capabilities
                    .supports_voice_edit,
                |d| {
                    d.child(
                        self.group_card("settings.selectionPolish.title")
                            .child(
                                self.setting(
                                    "settings.selectionPolish.hotkey",
                                    if cfg!(target_os = "linux") {
                                        "desktop.selectionToggle"
                                    } else {
                                        "settings.selectionPolish.hotkeyDesc"
                                    },
                                    self.p.button("selection-key", selection_key).on_press(
                                        self.click(cx, |s, w, cx| {
                                            s.capture_binding(
                                                super::shortcuts::Command::Selection,
                                                w,
                                                cx,
                                            )
                                        }),
                                    ),
                                ),
                            )
                            .child(self.option_row(
                                "/selectionPolishOutputMode",
                                "settings.selectionPolish.delivery",
                                "settings.selectionPolish.previewConfirmHint",
                                v.selection_polish_output_mode,
                                &[
                                    ("directReplace", "settings.selectionPolish.directReplace"),
                                    ("previewConfirm", "settings.selectionPolish.previewConfirm"),
                                ],
                                cx,
                            ))
                            .child(paragraph(
                                self.t("settings.selectionPolish.hint"),
                                12.5,
                                p.muted,
                            )),
                    )
                },
            )
            .child(insert)
            .child(startup)
    }
}
