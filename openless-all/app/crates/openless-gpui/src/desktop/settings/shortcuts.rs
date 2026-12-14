use super::*;
use crate::desktop::components::{ButtonSize, ButtonVariant, EmptyStateKind};
use crate::desktop::theme::RADIUS_CONTROL;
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
                    "translation" => Ok(()),
                    "skip" if !cfg!(windows) => Ok(()),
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
            key if key.len() == 1
                || (key.starts_with('f')
                    && key[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n))) =>
            {
                key.to_ascii_uppercase()
            }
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
        let s = self.scale();
        let c = self.colors;
        let key = binding(prefs, id);
        let target = id.to_owned();
        let recording = self.shortcut_target.as_deref() == Some(id);
        let text = if recording {
            self.t("settings.recording.comboRecordHint")
        } else {
            key.map(|k| k.display_label(self.backend.platform_profile()))
                .unwrap_or_else(|| self.t("settings.recording.comboRecordBtn"))
        };
        let mut trigger = self.ol_button(
            "capture",
            text,
            ButtonVariant::Secondary,
            ButtonSize::Sm,
            cx,
            move |view, window, cx| {
                if view.pending {
                    return;
                }
                view.notice = None;
                if recording {
                    view.cancel_capture(cx);
                    return;
                }
                view.begin_capture(target.clone(), window, cx);
            },
        );
        if recording {
            trigger = trigger
                .bg(c.blue_soft)
                .border_color(c.blue)
                .text_color(c.blue);
        }
        let mut right = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(6. * s))
            .flex_shrink_0()
            .child(trigger);
        if key.is_some() && !recording {
            let target = id.to_owned();
            right = right.child(self.ol_icon_button(
                "clear",
                "x",
                self.t("settings.recording.comboClear"),
                ButtonVariant::Ghost,
                ButtonSize::Sm,
                cx,
                move |view, _, cx| view.store_binding(target.clone(), None, cx),
            ));
        }
        if !id.starts_with("pack:") && !recording {
            let target = id.to_owned();
            right = right.child(self.ol_icon_button(
                "reset",
                "refresh",
                self.t("settings.recording.comboResetBtn"),
                ButtonVariant::Ghost,
                ButtonSize::Sm,
                cx,
                move |view, _, cx| {
                    let defaults =
                        UserPreferences::default_for_profile(view.backend.platform_profile());
                    view.store_binding(target.clone(), binding(&defaults, &target).cloned(), cx);
                },
            ));
        }
        let row = div()
            .id(gpui::SharedString::from(format!("shortcut-{id}")))
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12. * s))
            .min_h(px(58. * s))
            .py(px(10. * s))
            .border_b(px(0.5))
            .border_color(c.line_soft)
            .child(
                div()
                    .flex_1()
                    .min_w(px(140. * s))
                    .text_size(px(13.5 * s))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c.ink)
                    .child(title),
            )
            .child(right);
        let mut column = div().w_full().flex().flex_col().child(row);
        if recording {
            let mut controls = div()
                .mt(px(8. * s))
                .mb(px(6. * s))
                .p(px(10. * s))
                .rounded(px(RADIUS_CONTROL * s))
                .bg(c.blue_soft)
                .border_1()
                .border_color(c.blue)
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6. * s))
                .child(self.ol_button(
                    "abort-binding",
                    self.t("common.cancel"),
                    ButtonVariant::Ghost,
                    ButtonSize::Sm,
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
                    "MacDictationKey",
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
                controls = controls.child(self.ol_button(
                    primary,
                    key.display_label(self.backend.platform_profile()),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    move |view, _, cx| {
                        view.store_binding(target.clone(), Some(key.clone()), cx);
                    },
                ));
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
        let s = self.scale();
        let c = self.colors;
        let wide = self.settings_ui.viewport.width >= px(840. * s);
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

        let mut results = div().flex_1().min_w_0().flex().flex_col();
        let mut shown = 0usize;
        let total = COMMANDS.len() + self.data.packs.len();
        for (id, key) in COMMANDS {
            let filter = match id {
                "style" => 2,
                "open" => 3,
                _ => 1,
            };
            if self.settings_ui.shortcut_filter != 0 && self.settings_ui.shortcut_filter != filter {
                continue;
            }
            let title = self.t(key);
            if !matches(&title, id) && self.shortcut_target.as_deref() != Some(id) {
                continue;
            }
            results = results.child(self.shortcut_row(id, title, prefs, cx));
            if id == "skip" {
                results = results.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12. * s))
                        .min_h(px(58. * s))
                        .py(px(10. * s))
                        .border_b(px(0.5))
                        .border_color(c.line_soft)
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(140. * s))
                                .text_size(px(13.5 * s))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(c.ink)
                                .child(self.t("settings.shortcuts.skipAutoStylePicker")),
                        )
                        .child(self.ol_switch(
                            "settings.shortcuts.skipAutoStylePicker",
                            prefs.skip_auto_style_picker_enabled,
                            false,
                            self.pending,
                            cx,
                            |view, next, _, cx| {
                                view.update_control(
                                    "settings.shortcuts.skipAutoStylePicker",
                                    cx,
                                    move |p| p.skip_auto_style_picker_enabled = next,
                                );
                            },
                        )),
                );
            }
            shown += 1;
        }
        if needle.is_empty()
            && self.settings_ui.shortcut_filter <= 1
            && self.settings_ui.assigned_filter != 2
        {
            results = results
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12. * s))
                        .min_h(px(58. * s))
                        .py(px(10. * s))
                        .border_b(px(0.5))
                        .border_color(c.line_soft)
                        .child(
                            div()
                                .text_size(px(13.5 * s))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(c.ink)
                                .child(self.t("settings.shortcuts.cancel")),
                        )
                        .child(self.kbd_badge("Esc")),
                )
                .child(self.mode_controls(prefs, cx));
        } else if shown == 0 && self.settings_ui.shortcut_filter != 2 {
            results = results.child(
                div()
                    .py(px(24. * s))
                    .text_size(px(13. * s))
                    .text_color(c.ink_3)
                    .child(self.t("emptyStates.noResults.shortcutsTitle")),
            );
        }

        if matches!(self.settings_ui.shortcut_filter, 0 | 2) {
            let mut packs = div()
                .w_full()
                .mt(px(24. * s))
                .flex()
                .flex_col()
                .child(self.section_title(self.t("settings.shortcuts.stylePackTitle")))
                .child(
                    div()
                        .pb(px(8. * s))
                        .text_size(px(12.5 * s))
                        .text_color(c.ink_3)
                        .child(self.t("settings.shortcuts.stylePackDesc")),
                );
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
                    shown += 1;
                }
            }
            packs = packs.child(
                div().w_full().flex().justify_end().mt(px(12. * s)).child(
                    self.ol_button_icon(
                        "pick-pack",
                        if self.settings_ui.picking_pack {
                            "x"
                        } else {
                            "plus"
                        },
                        self.t(if self.settings_ui.picking_pack {
                            "common.cancel"
                        } else {
                            "settings.shortcuts.stylePackAdd"
                        }),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |view, _, cx| {
                            view.settings_ui.picking_pack ^= true;
                            view.cancel_capture(cx);
                        },
                    ),
                ),
            );
            results = results.child(packs);
        }

        let toolbar = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12. * s))
            .pb(px(14. * s))
            .child(
                div()
                    .w_full()
                    .max_w(px(520. * s))
                    .flex_1()
                    .child(self.search_field(&self.settings_ui.shortcut_query)),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .text_size(px(12. * s))
                    .text_color(c.ink_3)
                    .when_some(self.font_family("numbers"), |el, f| el.font_family(f))
                    .child(format!("{shown} / {total}")),
            );

        let filter_item = |id: (&'static str, usize),
                           label: String,
                           active: bool,
                           action: Box<
            dyn Fn(&mut Desktop, &mut gpui::Window, &mut Context<Desktop>),
        >| {
            div()
                .id(id)
                .tab_index(0)
                .flex()
                .items_center()
                .justify_start()
                .when(wide, |d| d.w_full())
                .px(px(10. * s))
                .py(px(8. * s))
                .rounded(px(RADIUS_CONTROL * s))
                .text_size(px(14. * s))
                .cursor_pointer()
                .when(active, |d| {
                    d.bg(c.surface_2)
                        .text_color(c.ink)
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(!active, |d| {
                    d.text_color(c.inactive)
                        .font_weight(FontWeight::MEDIUM)
                        .hover(move |st| st.bg(c.choice_hover_bg).text_color(c.choice_hover_ink))
                })
                .child(label)
                .on_click(cx.listener(move |view, _, window, cx| action(view, window, cx)))
        };

        let mut category_list = div()
            .flex()
            .when(wide, |d| d.flex_col().gap(px(2. * s)))
            .when(!wide, |d| d.flex_wrap().gap(px(4. * s)));
        for (index, key) in [
            "uiRefinement.all",
            "uiRefinement.recording",
            "uiRefinement.styles",
            "uiRefinement.system",
        ]
        .into_iter()
        .enumerate()
        {
            category_list = category_list.child(filter_item(
                ("filter", index),
                self.t(key),
                index == self.settings_ui.shortcut_filter,
                Box::new(move |view, _, cx| {
                    view.cancel_capture(cx);
                    view.settings_ui.shortcut_filter = index;
                }),
            ));
        }

        let mut status_list = div()
            .flex()
            .when(wide, |d| d.flex_col().gap(px(2. * s)))
            .when(!wide, |d| d.flex_wrap().gap(px(4. * s)));
        for (index, key) in [
            "uiRefinement.all",
            "uiRefinement.assigned",
            "uiRefinement.unassigned",
        ]
        .into_iter()
        .enumerate()
        {
            status_list = status_list.child(filter_item(
                ("assigned", index),
                self.t(key),
                index == self.settings_ui.assigned_filter,
                Box::new(move |view, _, cx| {
                    view.settings_ui.assigned_filter = index;
                    view.cancel_capture(cx);
                }),
            ));
        }

        let filters = div()
            .flex()
            .when(wide, |d| {
                d.w(px(196. * s))
                    .flex_shrink_0()
                    .flex_col()
                    .gap(px(22. * s))
            })
            .when(!wide, |d| d.w_full().flex_wrap().gap(px(14. * s)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6. * s))
                    .child(
                        div()
                            .px(px(10. * s))
                            .text_size(px(12. * s))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(c.ink_3)
                            .child(self.t("uiRefinement.category")),
                    )
                    .child(category_list),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6. * s))
                    .child(
                        div()
                            .px(px(10. * s))
                            .text_size(px(12. * s))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(c.ink_3)
                            .child(self.t("uiRefinement.status")),
                    )
                    .child(status_list),
            );

        let right_col = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .pb(px(8. * s))
                    .text_size(px(13. * s))
                    .text_color(c.ink_3)
                    .child(self.t("uiRefinement.shortcutHint")),
            )
            .child(results);

        let layout = div()
            .w_full()
            .flex()
            .items_start()
            .gap(px(24. * s))
            .when(!wide, |d| d.flex_col())
            .child(filters)
            .child(right_col);

        let accessibility_banner = if cfg!(target_os = "macos")
            && matches!(
                self.data.accessibility,
                Some(
                    openless_core::PermissionState::Denied
                        | openless_core::PermissionState::Restricted
                )
            ) {
            Some(
                div().pb(px(14. * s)).child(self.empty_state_card(
                    "lock",
                    EmptyStateKind::Failed,
                    self.t("onboarding.accessibilityTitle"),
                    Some(self.t("desktopGuide.accessibilityHint").into()),
                    Some(
                        self.ol_button(
                            "shortcuts-grant-accessibility",
                            self.t("onboarding.actionGrant"),
                            ButtonVariant::Blue,
                            ButtonSize::Sm,
                            cx,
                            |view, _, cx| view.permission_action(false, cx),
                        )
                        .into_any_element(),
                    ),
                )),
            )
        } else {
            None
        };

        div()
            .w_full()
            .flex()
            .flex_col()
            .when_some(accessibility_banner, |col, banner| col.child(banner))
            .child(toolbar)
            .child(layout)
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
