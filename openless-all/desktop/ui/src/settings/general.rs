use crate::{capsule::Preview, shell::Workspace, widgets::*};
use gpui::{prelude::*, *};
use openless_core::shared_types::{
    CapsuleTranscriptStyle, HotkeyMode, PasteShortcut, WindowsInsertionMode,
};
use openless_core::{
    normalize_linux_active_app_backend_priority, normalize_linux_insertion_backend_priority,
    normalize_linux_overlay_backend_priority, normalize_linux_selection_backend_priority,
};
use serde_json::json;

/// The four Linux-only backend priority groups. Each group is a collapsible
/// section (collapsed by default); expanding shows drag-reorderable rows with
/// horizontal insertion strips, and the order persists to the corresponding
/// `linux*BackendPriority` preference key.
#[derive(Clone, Copy)]
enum BackendGroup {
    Insertion,
    Overlay,
    ActiveApp,
    Selection,
}
impl BackendGroup {
    const ALL: [Self; 4] = [
        Self::Insertion,
        Self::Overlay,
        Self::ActiveApp,
        Self::Selection,
    ];
    fn index(self) -> usize {
        match self {
            Self::Insertion => 0,
            Self::Overlay => 1,
            Self::ActiveApp => 2,
            Self::Selection => 3,
        }
    }
    fn edit_path(self) -> &'static str {
        match self {
            Self::Insertion => "/linuxInsertionBackendPriority",
            Self::Overlay => "/linuxOverlayBackendPriority",
            Self::ActiveApp => "/linuxActiveAppBackendPriority",
            Self::Selection => "/linuxSelectionBackendPriority",
        }
    }
    fn title_key(self) -> &'static str {
        match self {
            Self::Insertion => "desktop.linuxBackendPriority",
            Self::Overlay => "desktop.linuxOverlayBackendPriority",
            Self::ActiveApp => "desktop.linuxActiveAppBackendPriority",
            Self::Selection => "desktop.linuxSelectionBackendPriority",
        }
    }
    fn desc_key(self) -> &'static str {
        match self {
            Self::Insertion => "desktop.linuxBackendPriorityDesc",
            Self::Overlay => "desktop.linuxOverlayBackendPriorityDesc",
            Self::ActiveApp => "desktop.linuxActiveAppBackendPriorityDesc",
            Self::Selection => "desktop.linuxSelectionBackendPriorityDesc",
        }
    }
}

fn insertion_probe_id(id: &str) -> Option<&'static str> {
    match id {
        "fcitx5" => Some("fcitx5"),
        "atSpi" => Some("atspi"),
        "ibus" => Some("ibusEngine"),
        "remoteDesktop" => Some("remoteDesktopKeyboard"),
        "syntheticCtrlV" => Some("syntheticCtrlV"),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
mod linux_insertion_tests {
    use super::insertion_probe_id;

    #[test]
    fn insertion_priority_rows_map_only_to_real_insertion_probes() {
        for id in ["fcitx5", "atSpi", "ibus", "remoteDesktop", "syntheticCtrlV"] {
            assert!(insertion_probe_id(id).is_some(), "{id}");
        }
        for id in ["waylandLayerShell", "foreignToplevel", "primary"] {
            assert!(insertion_probe_id(id).is_none(), "{id}");
        }
    }
}

#[derive(Default)]
pub(super) struct General {
    insertion_open: bool,
    overlay_open: bool,
    active_app_open: bool,
    selection_open: bool,
}
impl General {
    fn is_open(&self, group: BackendGroup) -> bool {
        match group {
            BackendGroup::Insertion => self.insertion_open,
            BackendGroup::Overlay => self.overlay_open,
            BackendGroup::ActiveApp => self.active_app_open,
            BackendGroup::Selection => self.selection_open,
        }
    }
    fn toggle(&mut self, group: BackendGroup) {
        let slot = match group {
            BackendGroup::Insertion => &mut self.insertion_open,
            BackendGroup::Overlay => &mut self.overlay_open,
            BackendGroup::ActiveApp => &mut self.active_app_open,
            BackendGroup::Selection => &mut self.selection_open,
        };
        *slot = !*slot;
    }
}

/// Drag payload for the Linux backend priority rows (right-handle drag, same
/// pattern as DSP processing order). Dropping on a gap strip inserts the
/// dragged backend at that gap; the strip highlights as a horizontal
/// insertion line while dragging over it. `group` keeps drops isolated to the
/// owning collapsible section.
#[derive(Clone)]
struct BackendDrag {
    group: usize,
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
        preview.read(cx).set_aurora(
            v.capsule_transcript_enabled
                && v.capsule_transcript_style == CapsuleTranscriptStyle::Aurora,
        );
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
            .child(crate::motion::Disclosure {
                id: "capsule-transcript-font-size".into(),
                body: v.capsule_transcript_enabled.then(|| {
                    let segments = self.p.segments();
                    let style_control = segments.track().children(
                        [
                            (
                                "default",
                                "settings.recording.capsuleTranscriptStyleDefault",
                                CapsuleTranscriptStyle::Default,
                            ),
                            (
                                "aurora",
                                "settings.recording.capsuleTranscriptStyleAurora",
                                CapsuleTranscriptStyle::Aurora,
                            ),
                        ]
                        .into_iter()
                        .map(|(id, key, style)| {
                            segments
                                .item(key, self.t(key), style == v.capsule_transcript_style)
                                .on_press(self.click(cx, move |s, _, cx| {
                                    s.edit("/capsuleTranscriptStyle", id, cx)
                                }))
                        }),
                    );
                    col()
                        .child(self.setting(
                            "settings.recording.capsuleTranscriptStyleLabel",
                            "settings.recording.capsuleTranscriptStyleDesc",
                            style_control,
                        ))
                        .child(self.setting(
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
                        ))
                }),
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
            .child(crate::motion::Disclosure {
                id: "recording-toggle-autostop".into(),
                body: (v.hotkey.mode == HotkeyMode::Toggle).then(|| {
                    col()
                        .child(self.switch_row(
                            "/silenceAutoStopEnabled",
                            "settings.recording.silenceAutoStopLabel",
                            "settings.recording.silenceAutoStopDesc",
                            v.silence_auto_stop_enabled,
                            cx,
                        ))
                        .child(crate::motion::Disclosure {
                            id: "recording-autostop-seconds".into(),
                            body: v.silence_auto_stop_enabled.then(|| {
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
                                )
                            }),
                        })
                }),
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
                .child(crate::motion::Disclosure {
                    id: "voice-activation-group".into(),
                    body: v
                        .voice_activation_enabled
                        .then(|| self.voice_activation_settings(cx)),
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
            .p(dp(12.))
            .rounded(radius::inner(radius::CARD, 16.))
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
            .child(crate::motion::Disclosure {
                id: "voice-activation-wake-phrase".into(),
                body: v.voice_activation_wake_enabled.then(|| {
                    self.string_row(
                        "/voiceActivationWakePhrase",
                        "settings.recording.voiceActivationWakePhrase",
                        "",
                        &v.voice_activation_wake_phrase,
                        1,
                        cx,
                    )
                }),
            })
            .child(self.switch_row(
                "/voiceActivationFinishEnabled",
                "settings.recording.voiceActivationFinishEnabled",
                "",
                v.voice_activation_finish_enabled,
                cx,
            ))
            .child(crate::motion::Disclosure {
                id: "voice-activation-finish-phrase".into(),
                body: v.voice_activation_finish_enabled.then(|| {
                    self.string_row(
                        "/voiceActivationFinishPhrase",
                        "settings.recording.voiceActivationFinishPhrase",
                        "",
                        &v.voice_activation_finish_phrase,
                        1,
                        cx,
                    )
                }),
            })
            .child(self.switch_row(
                "/voiceActivationTimeoutEnabled",
                "settings.recording.voiceActivationTimeoutEnabled",
                "",
                v.voice_activation_timeout_enabled,
                cx,
            ))
            .child(crate::motion::Disclosure {
                id: "voice-activation-timeout-seconds".into(),
                body: v.voice_activation_timeout_enabled.then(|| {
                    self.number_row(
                        "/voiceActivationTimeoutSeconds",
                        "settings.recording.voiceActivationTimeoutSeconds",
                        "",
                        v.voice_activation_timeout_seconds,
                        5,
                        300,
                        cx,
                    )
                }),
            })
    }

    fn linux_priority_ids(&self, group: BackendGroup) -> Vec<String> {
        match group {
            BackendGroup::Insertion => normalize_linux_insertion_backend_priority(
                &self.prefs.linux_insertion_backend_priority,
            )
            .into_iter()
            .map(|backend| backend.id().to_owned())
            .collect(),
            BackendGroup::Overlay => {
                normalize_linux_overlay_backend_priority(&self.prefs.linux_overlay_backend_priority)
                    .into_iter()
                    .map(|backend| backend.id().to_owned())
                    .collect()
            }
            BackendGroup::ActiveApp => normalize_linux_active_app_backend_priority(
                &self.prefs.linux_active_app_backend_priority,
            )
            .into_iter()
            .map(|backend| backend.id().to_owned())
            .collect(),
            BackendGroup::Selection => normalize_linux_selection_backend_priority(
                &self.prefs.linux_selection_backend_priority,
            )
            .into_iter()
            .map(|backend| backend.id().to_owned())
            .collect(),
        }
    }
    pub(super) fn linux_backend_label(&self, id: &str) -> SharedString {
        let key = match id {
            "fcitx5" => "desktop.linuxBackendFcitx5",
            "remoteDesktop" => "desktop.linuxBackendRemoteDesktop",
            "atSpi" | "atSpi2" => "desktop.linuxBackendAtSpi",
            "ibus" => "desktop.linuxBackendIbus",
            "syntheticCtrlV" => "desktop.linuxBackendSyntheticCtrlV",
            "waylandLayerShell" => "desktop.linuxBackendWaylandLayerShell",
            "waylandXdgToplevel" => "desktop.linuxBackendWaylandXdgToplevel",
            "x11Popup" => "desktop.linuxBackendX11Popup",
            "foreignToplevel" => "desktop.linuxBackendForeignToplevel",
            "compositor" => "desktop.linuxBackendCompositor",
            "primary" => "desktop.linuxBackendPrimary",
            other => return SharedString::from(other.to_owned()),
        };
        self.t(key)
    }
    fn move_linux_priority(
        &mut self,
        group: BackendGroup,
        index: usize,
        delta: isize,
        cx: &mut Context<Self>,
    ) {
        let mut next = self.linux_priority_ids(group);
        let target = index as isize + delta;
        if index >= next.len() || target < 0 || target >= next.len() as isize {
            return;
        }
        next.swap(index, target as usize);
        self.edit(group.edit_path(), json!(next), cx);
    }
    /// One collapsible Linux backend priority group (collapsed by default).
    /// Expanding shows drag-reorderable rows via the right-hand grip handle;
    /// gap strips between rows act as horizontal insertion lines. Dropping
    /// persists the new order to the group's `linux*BackendPriority` key.
    fn linux_backend_priority_group(&self, group: BackendGroup, cx: &Context<Self>) -> Div {
        let p = self.p;
        let group_id = group.index();
        let open = self.settings.general.is_open(group);
        let title = self.t(group.title_key());
        let header = p
            .control(("linux-priority-toggle", group_id))
            .disclosure(title.clone(), open)
            .justify_start()
            .h(dp(34.))
            .px(dp(6.))
            .gap(dp(6.))
            .child(crate::motion::chevron(
                ("linux-priority-chev", group_id),
                "chevRight",
                13.,
                p.muted,
                open,
                0.25,
            ))
            .child(label(title, 14., p.text))
            .on_press(self.click(cx, move |s, _, cx| {
                s.settings.general.toggle(group);
                cx.notify()
            }));
        let body = open.then(|| {
            let ids = self.linux_priority_ids(group);
            let labels: Vec<_> = ids.iter().map(|id| self.linux_backend_label(id)).collect();
            let mut body =
                col()
                    .gap(dp(2.))
                    .child(paragraph(self.t(group.desc_key()), 12., p.muted));
            for gap in 0..=ids.len() {
                let gap_p = p;
                body = body.child(
                    div()
                        .id(SharedString::from(format!(
                            "linux-priority-gap-{group_id}-{gap}"
                        )))
                        .relative()
                        .h(px(10.))
                        .w_full()
                        .flex_shrink_0()
                        .drag_over::<BackendDrag>(move |style, drag, _, _| {
                            if drag.group == group_id {
                                style.border_t(px(3.)).border_color(gap_p.blue)
                            } else {
                                style
                            }
                        })
                        .on_drop(cx.listener(move |s, drag: &BackendDrag, _, cx| {
                            if drag.group != group_id || drag.index == gap || drag.index + 1 == gap
                            {
                                return;
                            }
                            let mut next = s.linux_priority_ids(group);
                            if drag.index >= next.len() {
                                return;
                            }
                            let item = next.remove(drag.index);
                            let target = if drag.index < gap { gap - 1 } else { gap };
                            next.insert(target.min(next.len()), item);
                            s.edit(group.edit_path(), json!(next), cx);
                        })),
                );
                if gap == ids.len() {
                    break;
                }
                let i = gap;
                let name = labels[i].clone();
                let drag = BackendDrag {
                    group: group_id,
                    index: i,
                    name: name.clone(),
                    p,
                };
                let handle = row()
                    .id(SharedString::from(format!(
                        "linux-priority-handle-{group_id}-{i}"
                    )))
                    .size(dp(27.))
                    .justify_center()
                    .cursor_grab()
                    .hover_label(self.t("desktop.linuxBackendReorderHint"))
                    .child(icon("grip", 15., p.muted))
                    .on_drag(drag, |item, _, _, cx| cx.new(|_| item.clone()));
                let probe = insertion_probe_id(&ids[i])
                    .map(|id| self.settings.privacy.system["capabilities"][id].clone())
                    .filter(|capability| !capability.is_null());
                let status = probe.as_ref().map(|capability| {
                    let key = match capability["probeState"].as_str().unwrap_or("unavailable") {
                        "verified" => "desktop.linuxCapabilityReady",
                        "failed" => "desktop.linuxCapabilityNotReady",
                        "unsupported" => "desktop.linuxCapabilityUnsupported",
                        _ => "desktop.linuxCapabilityUnavailable",
                    };
                    self.t(key)
                });
                let reorder = row()
                    .gap(dp(3.))
                    .when(i > 0, |d| {
                        d.child(
                            p.tool("priority-up", "chevUp", self.t("desktop.linuxMoveUp"))
                                .on_press(self.click(cx, move |s, _, cx| {
                                    s.move_linux_priority(group, i, -1, cx)
                                })),
                        )
                    })
                    .when(i + 1 < ids.len(), |d| {
                        d.child(
                            p.tool("priority-down", "chevDown", self.t("desktop.linuxMoveDown"))
                                .on_press(self.click(cx, move |s, _, cx| {
                                    s.move_linux_priority(group, i, 1, cx)
                                })),
                        )
                    });
                body = body.child(
                    row()
                        .id(SharedString::from(format!(
                            "linux-priority-row-{group_id}-{i}"
                        )))
                        .h(dp(40.))
                        .gap(dp(9.))
                        .rounded(dp(10.))
                        .px(dp(6.))
                        .items_center()
                        .child(p.badge((i + 1).to_string()))
                        .child(label(name, 14., p.text).flex_1())
                        .when_some(status, |d, status| d.child(label(status, 11., p.muted)))
                        .child(reorder)
                        .child(handle),
                );
            }
            body
        });
        col()
            .gap(dp(2.))
            .child(header)
            .child(crate::motion::Disclosure {
                id: ("linux-priority-body", group_id).into(),
                body,
            })
    }
    /// Linux-only four collapsible backend priority groups (all collapsed by
    /// default): text insertion, floating overlay, active-app reads, and
    /// selection reads. Each list persists independently and is consumed live
    /// by the Linux host/runtime on the next operation.
    fn linux_backend_priority_settings(&self, cx: &Context<Self>) -> Div {
        col().gap(dp(2.)).children(
            BackendGroup::ALL
                .into_iter()
                .map(|group| self.linux_backend_priority_group(group, cx)),
        )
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
                .child(crate::motion::Disclosure {
                    id: "win-sendinput-newline".into(),
                    body: (v.windows_insertion_mode == WindowsInsertionMode::SendInput
                        || v.streaming_insert)
                        .then(|| {
                            self.option_row(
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
                            )
                        }),
                })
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
        #[cfg(target_os = "linux")]
        let insert = insert.child(self.linux_permissions(cx));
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
                                    "settings.selectionPolish.hotkeyDesc",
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
