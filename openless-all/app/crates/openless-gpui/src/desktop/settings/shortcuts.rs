use super::*;
use openless_core::{HotkeyMode, ShortcutBinding, shared_types::StylePackHotkey};

const COMMANDS: [(&str, &str); 7] = [
    ("dictation", "settings.shortcuts.startStop"),
    ("translation", "translation.title"),
    ("skip", "settings.shortcuts.skipAutoStyle"),
    ("note", "settings.shortcuts.quickNote"),
    ("selection", "settings.selectionWorkspace.polishHotkey"),
    ("style", "settings.shortcuts.switchStyle"),
    ("open", "settings.shortcuts.openApp"),
];

fn binding<'a>(p: &'a UserPreferences, id: &str) -> Option<&'a ShortcutBinding> {
    match id {
        "dictation" => Some(&p.dictation_hotkey),
        "translation" => Some(&p.translation_hotkey),
        "skip" => Some(&p.skip_auto_style_hotkey),
        "note" => p.quick_note_hotkey.as_ref(),
        "selection" => p.selection_polish_hotkey.as_ref(),
        "style" => p.switch_style_hotkey.as_ref(),
        "open" => p.open_app_hotkey.as_ref(),
        pack => p
            .style_pack_hotkeys
            .iter()
            .find(|entry| Some(entry.pack_id.as_str()) == pack.strip_prefix("pack:"))
            .map(|entry| &entry.binding),
    }
    .filter(|key| !key.is_unassigned())
}

fn assign(p: &mut UserPreferences, id: &str, value: Option<ShortcutBinding>) {
    match id {
        "dictation" => {
            p.dictation_hotkey = value.unwrap_or_else(ShortcutBinding::unassigned);
            openless_core::sync_dictation_hotkey_legacy_fields(p);
        }
        "translation" => p.translation_hotkey = value.unwrap_or_else(ShortcutBinding::unassigned),
        "skip" => p.skip_auto_style_hotkey = value.unwrap_or_else(ShortcutBinding::unassigned),
        "note" => p.quick_note_hotkey = value,
        "selection" => p.selection_polish_hotkey = value,
        "style" => p.switch_style_hotkey = value,
        "open" => p.open_app_hotkey = value,
        _ => {
            if let Some(pack) = id.strip_prefix("pack:") {
                p.style_pack_hotkeys.retain(|entry| entry.pack_id != pack);
                if let Some(binding) = value {
                    p.style_pack_hotkeys.push(StylePackHotkey {
                        pack_id: pack.into(),
                        binding,
                    });
                }
            }
        }
    }
}

impl Desktop {
    fn begin_capture(&mut self, target: String, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        if self.backend.dictation_cancel_target().is_some() {
            self.notice = Some(self.t("history.retranscribeErrors.Active"));
            cx.notify();
            return;
        }
        if self.binding_shortcut {
            // Changing rows retains the same native lease.
            if let Some(capture) = self.shortcut_capture.as_mut() {
                capture.candidate = None;
                capture.released = false;
            }
            self.shortcut_target = Some(target);
            self.settings_ui.modifier = None;
            window.focus(&self.settings_ui.capture_focus);
            cx.notify();
            return;
        }
        #[cfg(not(target_os = "linux"))]
        let guard = match openless_gpui_native::pause_shortcuts() {
            Ok(guard) => guard,
            Err(error) => {
                self.notice = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        #[cfg(target_os = "linux")]
        let owner = uuid::Uuid::new_v4();
        #[cfg(target_os = "linux")]
        let (guard, replies) = crate::linux::ShortcutCapture::start(owner);
        let blur = cx.on_blur(&self.settings_ui.capture_focus, window, |view, _, cx| {
            if view.binding_shortcut {
                view.cancel_capture(cx);
            }
        });
        self.shortcut_capture = Some(crate::desktop::ShortcutCapture {
            #[cfg(target_os = "linux")]
            owner,
            _guard: guard,
            _blur: blur,
            ready: !cfg!(target_os = "linux"),
            candidate: None,
            released: false,
            saving: None,
        });
        self.shortcut_target = Some(target);
        self.binding_shortcut = true;
        self.settings_ui.modifier = None;
        window.focus(&self.settings_ui.capture_focus);
        #[cfg(target_os = "linux")]
        cx.spawn(async move |view, cx| {
            while let Ok(result) = replies.recv().await {
                if view
                    .update(cx, |view, cx| {
                        let Some(capture) =
                            view.shortcut_capture.as_mut().filter(|c| c.owner == owner)
                        else {
                            return;
                        };
                        match result {
                            Ok(()) => {
                                capture.ready = true;
                                cx.notify();
                            }
                            Err(error) => {
                                view.notice = Some(error);
                                view.cancel_capture(cx);
                            }
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    pub(in crate::desktop) fn shortcut_key_down(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if !self.binding_shortcut {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
        if event.keystroke.key == "escape" {
            self.notice = None;
            self.cancel_capture(cx);
            return;
        }
        if let Some(capture) = self.shortcut_capture.as_mut()
            && capture.ready
            && !event.is_held
            && capture.candidate.is_none()
        {
            self.settings_ui.modifier = None;
            capture.candidate = Some(event.keystroke.clone());
            capture.released = false;
        }
    }

    pub(in crate::desktop) fn shortcut_key_up(
        &mut self,
        event: &gpui::KeyUpEvent,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if !self.binding_shortcut {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
        if let Some(capture) = self.shortcut_capture.as_mut()
            && capture
                .candidate
                .as_ref()
                .is_some_and(|key| key.key.eq_ignore_ascii_case(&event.keystroke.key))
        {
            capture.released = true;
            self.finish_released_shortcut(event.keystroke.modifiers, cx);
        }
    }

    fn finish_released_shortcut(&mut self, modifiers: gpui::Modifiers, cx: &mut Context<Self>) {
        if modifiers.function || !key_modifiers(modifiers).is_empty() {
            return;
        }
        if let Some(capture) = self.shortcut_capture.as_mut()
            && capture.released
            && let Some(key) = capture.candidate.take()
        {
            capture.released = false;
            self.capture_binding(&key, cx);
        }
    }

    pub(in crate::desktop) fn cancel_capture(&mut self, cx: &mut Context<Self>) {
        if self
            .shortcut_capture
            .as_ref()
            .is_some_and(|c| c.saving.is_none())
        {
            self.shortcut_capture = None;
        }
        self.shortcut_target = None;
        self.binding_shortcut = false;
        self.settings_ui.modifier = None;
        cx.notify();
    }

    fn store_binding(
        &mut self,
        target: String,
        next: Option<ShortcutBinding>,
        cx: &mut Context<Self>,
    ) {
        if self.pending || self.shortcut_capture.as_ref().is_some_and(|c| !c.ready) {
            return;
        }
        let profile = self.backend.platform_profile();
        let mut candidate = self.backend.get_preferences();
        if let Some(key) = next.as_ref() {
            let valid = openless_core::validate_shortcut_binding(key, profile)
                .map_err(|error| error.to_string())
                .and_then(|_| match target.as_str() {
                    "dictation" => openless_core::reject_bare_shift_dictation_shortcut(key),
                    "translation" | "skip" => Ok(()),
                    _ => openless_core::reject_modifier_only_action_shortcut(key),
                });
            if let Err(error) = valid {
                self.notice = Some(error.to_string());
                cx.notify();
                return;
            }
        }
        assign(&mut candidate, &target, next.clone());
        let check = openless_core::reject_hotkey_collisions(&candidate, profile).and_then(|_| {
            openless_core::reject_style_pack_hotkey_conflicts(
                &candidate.style_pack_hotkeys,
                &candidate,
                profile,
            )
        });
        if let Err(error) = check {
            self.notice = Some(format!(
                "{} · {error}",
                self.t("settings.recording.comboConflict")
            ));
            cx.notify();
            return;
        }
        self.settings_ui.picking_pack = false;
        self.update_setting(cx, move |p| assign(p, &target, next));
        if let Some(capture) = self.shortcut_capture.as_mut() {
            capture.saving = Some(self.operation);
        }
        self.cancel_capture(cx);
    }

    pub(in crate::desktop) fn capture_binding(
        &mut self,
        key: &gpui::Keystroke,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.shortcut_target.clone() else {
            self.cancel_capture(cx);
            return;
        };
        self.settings_ui.modifier = None;
        let modifiers = key_modifiers(key.modifiers);
        if modifiers.is_empty() && key.key.chars().count() == 1 {
            self.notice = Some(self.t("settings.recording.comboNeedKey"));
            cx.notify();
            return;
        }
        let primary = match key.key.as_str() {
            "space" => "Space".into(),
            "enter" => "Enter".into(),
            "backspace" => "Backspace".into(),
            key if key.len() == 1 || key.starts_with('f') => key.to_ascii_uppercase(),
            other => other.to_owned(),
        };
        self.store_binding(target, Some(ShortcutBinding { primary, modifiers }), cx);
    }

    pub(in crate::desktop) fn shortcut_row(
        &self,
        id: &str,
        title: String,
        prefs: &UserPreferences,
        cx: &Context<Self>,
    ) -> Div {
        let key = binding(prefs, id);
        let target = id.to_owned();
        let recording = self.shortcut_target.as_deref() == Some(id);
        let text = if recording {
            self.t("settings.recording.comboRecordHint")
        } else {
            key.map(|k| k.display_label(self.backend.platform_profile()))
                .unwrap_or_else(|| self.t("settings.recording.comboRecordBtn"))
        };
        let mut row = self
            .row()
            .id(gpui::SharedString::from(format!("shortcut-{id}")))
            .flex_wrap()
            .min_h(px(48. * self.scale()))
            .border_b_1()
            .border_color(self.colors.line)
            .child(div().flex_1().min_w(px(108. * self.scale())).child(title))
            .child(
                self.button("capture", text, cx, move |view, window, cx| {
                    if view.pending {
                        return;
                    }
                    view.notice = None;
                    if recording {
                        view.cancel_capture(cx);
                        return;
                    }
                    view.begin_capture(target.clone(), window, cx);
                })
                .bg(self.colors.surface)
                .border_1()
                .border_color(if recording {
                    self.colors.accent
                } else {
                    self.colors.line
                }),
            );
        if key.is_some() && !recording {
            let target = id.to_owned();
            row = row.child(self.icon_button(
                "clear",
                "x",
                self.t("settings.recording.comboClear"),
                cx,
                move |view, _, cx| view.store_binding(target.clone(), None, cx),
            ));
        }
        if !id.starts_with("pack:") && !recording {
            let target = id.to_owned();
            row = row.child(self.icon_button(
                "reset",
                "refresh",
                self.t("settings.recording.comboResetBtn"),
                cx,
                move |view, _, cx| {
                    let defaults =
                        UserPreferences::default_for_profile(view.backend.platform_profile());
                    view.store_binding(target.clone(), binding(&defaults, &target).cloned(), cx);
                },
            ));
        }
        let mut column = div().flex().flex_col().child(row);
        if recording {
            let mut controls = self.row().flex_wrap().child(self.button(
                "abort-binding",
                self.t("common.cancel"),
                cx,
                |view, _, cx| view.cancel_capture(cx),
            ));
            let options: &[&str] = match id {
                "translation" => &["Shift"],
                "skip" if cfg!(target_os = "macos") => &[
                    "RightOption",
                    "LeftOption",
                    "RightControl",
                    "LeftControl",
                    "RightCommand",
                    "LeftCommand",
                ],
                "dictation" if cfg!(target_os = "macos") => &[
                    "Fn",
                    "RightOption",
                    "LeftOption",
                    "RightControl",
                    "LeftControl",
                    "RightCommand",
                    "LeftCommand",
                ],
                "dictation" => &[
                    "RightAlt",
                    "LeftAlt",
                    "RightControl",
                    "LeftControl",
                    "Mouse4",
                    "Mouse5",
                ],
                _ => &[],
            };
            for &primary in options {
                let target = id.to_owned();
                let key = ShortcutBinding {
                    primary: primary.into(),
                    modifiers: Vec::new(),
                };
                controls = controls.child(
                    self.button(
                        primary,
                        key.display_label(self.backend.platform_profile()),
                        cx,
                        move |view, _, cx| {
                            view.store_binding(target.clone(), Some(key.clone()), cx);
                        },
                    )
                    .bg(self.colors.active),
                );
            }
            column = column
                .track_focus(&self.settings_ui.capture_focus)
                .on_modifiers_changed(cx.listener(
                    |view, event: &gpui::ModifiersChangedEvent, _, cx| {
                        let Some(target) = view.shortcut_target.clone() else {
                            return;
                        };
                        let m = event.modifiers;
                        let Some(capture) = view.shortcut_capture.as_ref().filter(|c| c.ready)
                        else {
                            return;
                        };
                        if capture.candidate.is_some() {
                            view.finish_released_shortcut(m, cx);
                            return;
                        }
                        let next = if m.function && target == "dictation" {
                            Some("Fn")
                        } else if m.shift && target == "translation" {
                            Some("Shift")
                        } else {
                            None
                        };
                        if !m.function && key_modifiers(m).is_empty() {
                            if let Some(key) = view.settings_ui.modifier.take() {
                                view.store_binding(
                                    target,
                                    Some(ShortcutBinding {
                                        primary: key.into(),
                                        modifiers: Vec::new(),
                                    }),
                                    cx,
                                );
                            }
                        } else {
                            view.settings_ui.modifier = next;
                        }
                    },
                ))
                .child(controls);
            for (direction, primary) in [
                (gpui::NavigationDirection::Back, "Mouse4"),
                (gpui::NavigationDirection::Forward, "Mouse5"),
            ] {
                let target = id.to_owned();
                column = column.on_mouse_up(
                    gpui::MouseButton::Navigate(direction),
                    cx.listener(move |view, event: &gpui::MouseUpEvent, _, cx| {
                        view.store_binding(
                            target.clone(),
                            Some(ShortcutBinding {
                                primary: primary.into(),
                                modifiers: key_modifiers(event.modifiers),
                            }),
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                );
            }
        }
        column
    }

    pub(super) fn mode_controls(&self, prefs: &UserPreferences, cx: &Context<Self>) -> Div {
        self.choices(
            "settings.recording.modeLabel",
            prefs.hotkey.mode,
            &[
                (HotkeyMode::Toggle, "settings.recording.modeToggle"),
                (HotkeyMode::Hold, "settings.recording.modeHold"),
                (HotkeyMode::Auto, "settings.recording.modeAuto"),
            ],
            cx,
            |p, mode| p.hotkey.mode = mode,
        )
    }

    pub(super) fn shortcuts(&self, prefs: &UserPreferences, cx: &Context<Self>) -> Div {
        let needle = self
            .settings_ui
            .shortcut_query
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let profile = self.backend.platform_profile();
        let matches = |title: &str, id: &str| {
            if self.settings_ui.assigned_filter != 0
                && (self.settings_ui.assigned_filter == 1) != binding(prefs, id).is_some()
            {
                return false;
            }
            let label = binding(prefs, id)
                .map(|b| {
                    format!(
                        "{} {} {}",
                        b.display_label(profile),
                        b.primary,
                        b.modifiers.join(" ")
                    )
                })
                .unwrap_or_default();
            format!("{title} {label}").to_lowercase().contains(&needle)
        };
        let mut toolbar = self.row().flex_wrap().child(
            div().min_w(px(140. * self.scale())).flex_1().child(
                Input::new(&self.settings_ui.shortcut_query)
                    .prefix(crate::assets::icon("search"))
                    .cleanable(true),
            ),
        );
        for (index, key) in [
            "uiRefinement.all",
            "uiRefinement.recording",
            "uiRefinement.styles",
            "uiRefinement.system",
        ]
        .into_iter()
        .enumerate()
        {
            toolbar = toolbar.child(
                self.button(("filter", index), self.t(key), cx, move |view, _, cx| {
                    view.cancel_capture(cx);
                    view.settings_ui.shortcut_filter = index;
                })
                .when(index == self.settings_ui.shortcut_filter, |b| {
                    b.bg(self.colors.active)
                }),
            );
        }
        let mut assigned = self
            .row()
            .flex_wrap()
            .child(self.label(self.t("uiRefinement.status")));
        for (i, key) in [
            "uiRefinement.all",
            "uiRefinement.assigned",
            "uiRefinement.unassigned",
        ]
        .into_iter()
        .enumerate()
        {
            assigned = assigned.child(
                self.button(("assigned", i), self.t(key), cx, move |view, _, cx| {
                    view.settings_ui.assigned_filter = i;
                    view.cancel_capture(cx);
                })
                .when(i == self.settings_ui.assigned_filter, |b| {
                    b.bg(self.colors.active)
                }),
            );
        }
        let mut content = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(toolbar)
            .child(assigned)
            .child(self.label(self.t("uiRefinement.shortcutHint")));
        {
            let mut group = self.card().gap_1();
            let mut count = 0;
            for (id, key) in COMMANDS {
                let filter = match id {
                    "style" => 2,
                    "open" => 3,
                    _ => 1,
                };
                if self.settings_ui.shortcut_filter != 0
                    && self.settings_ui.shortcut_filter != filter
                {
                    continue;
                }
                let title = self.t(key);
                if !matches(&title, id) && self.shortcut_target.as_deref() != Some(id) {
                    continue;
                }
                group = group.child(self.shortcut_row(id, title, prefs, cx));
                if id == "skip" {
                    group = group.child(self.switch(
                        "settings.shortcuts.skipAutoStylePicker",
                        prefs.skip_auto_style_picker_enabled,
                        cx,
                        |p, v| p.skip_auto_style_picker_enabled = v,
                    ));
                }
                count += 1;
            }
            if needle.is_empty()
                && self.settings_ui.shortcut_filter <= 1
                && self.settings_ui.assigned_filter != 2
            {
                group = group
                    .child(
                        self.setting_row("settings.shortcuts.cancel")
                            .child(self.label("Esc")),
                    )
                    .child(self.mode_controls(prefs, cx));
            } else if count == 0 && self.settings_ui.shortcut_filter != 2 {
                group = group.child(self.label(self.t("emptyStates.noResults.shortcutsTitle")));
            }
            content = content.child(group);
        }
        if matches!(self.settings_ui.shortcut_filter, 0 | 2) {
            let mut packs = self
                .card()
                .child(self.t("settings.shortcuts.stylePackTitle"))
                .child(self.label(self.t("settings.shortcuts.stylePackDesc")));
            for pack in &self.data.packs {
                let id = format!("pack:{}", pack.id);
                if !matches(&pack.name, &id) && self.shortcut_target.as_ref() != Some(&id) {
                    continue;
                }
                if binding(prefs, &id).is_some()
                    || self.settings_ui.picking_pack
                    || self.settings_ui.assigned_filter == 2
                    || !needle.is_empty()
                {
                    packs = packs.child(self.shortcut_row(&id, pack.name.clone(), prefs, cx));
                }
            }
            content = content.child(packs.child(self.button(
                "pick-pack",
                self.t(if self.settings_ui.picking_pack {
                    "common.cancel"
                } else {
                    "settings.shortcuts.stylePackAdd"
                }),
                cx,
                |view, _, cx| {
                    view.settings_ui.picking_pack ^= true;
                    view.cancel_capture(cx);
                },
            )));
        }
        content
    }
}

fn key_modifiers(modifiers: gpui::Modifiers) -> Vec<String> {
    [
        (modifiers.control, "Ctrl"),
        (modifiers.alt, "Alt"),
        (modifiers.shift, "Shift"),
        (modifiers.platform, "Meta"),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .map(|(_, name)| name.to_owned())
    .collect()
}
