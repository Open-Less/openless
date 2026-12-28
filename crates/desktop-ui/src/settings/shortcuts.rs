use crate::{actions::MenuEntry, shell::Workspace, widgets::*};
use gpui::{prelude::*, *};
use openless_core::{ShortcutBinding as Binding, shared_types::StylePackHotkey};
use serde_json::{Value, json};
use std::{collections::BTreeMap, rc::{Rc, Weak}, sync::Arc};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Command {
    Record,
    Translation,
    Skip,
    Note,
    Selection,
    Previous,
    Show,
    Style(String),
}
impl Command {
    fn key(&self) -> &'static str {
        match self {
            Self::Record => "/dictationHotkey",
            Self::Translation => "/translationHotkey",
            Self::Skip => "/skipAutoStyleHotkey",
            Self::Note => "/quickNoteHotkey",
            Self::Selection => "/selectionPolishHotkey",
            Self::Previous => "/switchStyleHotkey",
            Self::Show => "/openAppHotkey",
            Self::Style(_) => "/stylePackHotkeys",
        }
    }
    fn group(&self) -> usize {
        match self {
            Self::Previous | Self::Style(_) => 2,
            Self::Show => 3,
            _ => 1,
        }
    }
    fn title(&self, s: &Workspace) -> SharedString {
        s.t(match self {
            Self::Record => "settings.shortcuts.startStop",
            Self::Translation => "translation.title",
            Self::Skip => "settings.shortcuts.skipAutoStyle",
            Self::Note => "settings.shortcuts.quickNote",
            Self::Selection => "settings.selectionPolish.title",
            Self::Previous => "settings.shortcuts.switchStyle",
            Self::Show => "settings.shortcuts.openApp",
            Self::Style(id) => {
                return s
                    .styles
                    .iter()
                    .find(|pack| pack.id == *id)
                    .map(|pack| s.style_label(pack))
                    .unwrap_or_else(|| id.clone().into());
            }
        })
    }
    fn value<'a>(&self, p: &'a openless_core::UserPreferences) -> Option<&'a Binding> {
        match self {
            Self::Record => Some(&p.dictation_hotkey),
            Self::Translation => Some(&p.translation_hotkey),
            Self::Skip => Some(&p.skip_auto_style_hotkey),
            Self::Note => p.quick_note_hotkey.as_ref(),
            Self::Selection => p.selection_polish_hotkey.as_ref(),
            Self::Previous => p.switch_style_hotkey.as_ref(),
            Self::Show => p.open_app_hotkey.as_ref(),
            Self::Style(id) => p
                .style_pack_hotkeys
                .iter()
                .find(|item| item.pack_id == *id)
                .map(|item| &item.binding),
        }
        .filter(|value| !value.is_unassigned())
    }
    fn default_binding(&self, profile: &openless_core::PlatformProfile) -> Option<Binding> {
        let defaults = openless_core::UserPreferences::default_for_profile(profile);
        self.value(&defaults).cloned()
    }
}
fn single(name: &str) -> Binding {
    Binding {
        primary: name.into(),
        modifiers: vec![],
    }
}

fn format_record_shortcut_title(
    lang: crate::locale::Language,
    mode: openless_core::HotkeyMode,
) -> SharedString {
    let suffix = match mode {
        openless_core::HotkeyMode::Auto => "hotkey.modeAutoSuffix",
        openless_core::HotkeyMode::Hold => "hotkey.modeHoldSuffix",
        _ => "hotkey.modeToggleSuffix",
    };
    format!(
        "{}{}",
        lang.t("settings.shortcuts.recordBase"),
        lang.t(suffix)
    )
    .into()
}

#[derive(Default)]
pub(super) struct Shortcuts {
    category: usize,
    status: usize,
    capture: Option<Capture>,
    // The dialog owns cancellation. On confirmation the queued settings
    // write takes over until the platform has installed or rolled back the edit.
    suspension: Weak<Suspended>,
    pending_save: Option<Rc<Suspended>>,
    error: Option<(SharedString, bool)>,
}
struct Capture {
    dialog: u64,
    command: Command,
    pending: Option<Binding>,
    primary_down: bool,
}
pub(crate) struct Suspended(Arc<dyn crate::Platform>);
impl Drop for Suspended {
    fn drop(&mut self) {
        if let Err(error) = self.0.capture_shortcuts(false) {
            log::warn!("Resume shortcut handlers: {error}")
        }
    }
}

fn modifier_tags(m: Modifiers, sides: Option<[bool; 8]>) -> Vec<String> {
    let mut tags = Vec::new();
    for (i, (active, key)) in [
        (m.control, "ctrl"),
        (m.alt, "alt"),
        (m.shift, "shift"),
        (m.platform, "cmd"),
    ]
    .into_iter()
    .enumerate()
    {
        if !active {
            continue;
        }
        let Some(sides) = sides else {
            tags.push(key.into());
            continue;
        };
        let left = sides[i * 2];
        let right = sides[i * 2 + 1];
        if left || !right {
            tags.push(format!("{key}-left"))
        }
        if right {
            tags.push(format!("{key}-right"))
        }
    }
    tags
}
fn modifier_binding(m: Modifiers, cmd: &Command, sides: [bool; 8]) -> Option<Binding> {
    if cfg!(target_os = "macos") && m.function {
        return Some(single("Fn"));
    }
    let tags = modifier_tags(m, Some(sides));
    if tags.len() >= 2 && *cmd == Command::Record {
        return Some(Binding {
            primary: "ModifierChord".into(),
            modifiers: tags,
        });
    }
    if tags.len() != 1 {
        return None;
    }
    Some(single(match tags[0].as_str() {
        "ctrl-left" => "LeftControl",
        "ctrl-right" => "RightControl",
        "cmd-left" => "LeftCommand",
        "cmd-right" => "RightCommand",
        "alt-left" => "LeftOption",
        "alt-right" => "RightOption",
        "shift-left" | "shift-right" if *cmd == Command::Translation => "Shift",
        "shift-left" => "LeftShift",
        "shift-right" => "RightShift",
        _ => return None,
    }))
}
impl Workspace {
    fn build_binding(&self, command: &Command, binding: Option<Binding>) -> Result<Value, String> {
        let profile = self.desktop.core.platform_profile();
        if let Some(binding) = &binding {
            openless_core::validate_shortcut_binding(binding, profile)
                .map_err(|e| e.to_string())?;
            if *command != Command::Record {
                openless_core::reject_side_specific_non_dictation(binding)?
            }
            if matches!(
                command,
                Command::Previous | Command::Note | Command::Show | Command::Style(_)
            ) {
                openless_core::reject_modifier_only_action_shortcut(binding)?;
            }
            if *command == Command::Record {
                openless_core::reject_bare_shift_dictation_shortcut(binding)?
            }
            if *command == Command::Skip && cfg!(windows) && binding.modifiers.is_empty() {
                return Err(self
                    .t("settings.shortcuts.skipAutoStyleComboRequired")
                    .to_string());
            }
        }
        let value = match command {
            Command::Record | Command::Translation | Command::Skip => {
                json!(binding.unwrap_or_else(Binding::unassigned))
            }
            Command::Style(id) => {
                let mut items = self.prefs.style_pack_hotkeys.clone();
                let index = items
                    .iter()
                    .position(|it| it.pack_id == *id)
                    .unwrap_or(items.len());
                items.retain(|item| item.pack_id != *id);
                if let Some(binding) = binding {
                    items.insert(
                        index.min(items.len()),
                        StylePackHotkey {
                            pack_id: id.clone(),
                            binding,
                        },
                    )
                }
                json!(items)
            }
            _ => json!(binding),
        };
        let mut draft = openless_core::preference_patch::patch_preferences(
            &self.prefs,
            &BTreeMap::from([(command.key().to_string(), value.clone())]),
            profile,
        )
        .map_err(|e| e.to_string())?;
        openless_core::sync_dictation_hotkey_legacy_fields(&mut draft);
        openless_core::reject_hotkey_collisions(&draft, profile)?;
        Ok(value)
    }
    fn write_binding(
        &mut self,
        command: &Command,
        binding: Option<Binding>,
        offer_undo: bool,
        cx: &mut Context<Self>,
    ) {
        let previous = command.value(&self.prefs).cloned();
        match self.build_binding(command, binding) {
            Ok(value) => {
                self.settings.keys.error = None;
                if self.capturing() {
                    self.settings.keys.pending_save = self.settings.keys.suspension.upgrade();
                    self.confirmed(cx);
                    self.settings.keys.capture = None;
                }
                self.edit(command.key(), value, cx);
                if offer_undo {
                    let undo_cmd = command.clone();
                    self.toast_undo(
                        self.t("desktop.shortcutReset"),
                        std::rc::Rc::new(move |s, _, cx| {
                            s.write_binding(&undo_cmd, previous.clone(), false, cx);
                        }),
                        cx,
                    );
                }
            }
            Err(error) => {
                if self.capturing() {
                    let state = self.settings.keys.capture.as_mut().unwrap();
                    state.pending = None;
                    state.primary_down = false;
                    self.problem(error, cx);
                } else {
                    self.settings.keys.error = Some((error.into(), false));
                    cx.notify();
                }
            }
        }
    }
    pub(crate) fn take_shortcut_suspension(&mut self) -> Option<Rc<Suspended>> {
        self.settings.keys.pending_save.take()
    }

    fn capturing(&self) -> bool {
        self.has_dialog()
            && self
                .settings
                .keys
                .capture
                .as_ref()
                .is_some_and(|v| v.dialog == self.modal_id())
    }
    fn finish_binding(&mut self, cx: &mut Context<Self>) {
        if !self.capturing() {
            return;
        }
        let capture = self.settings.keys.capture.as_mut().unwrap();
        let command = capture.command.clone();
        if let Some(binding) = capture.pending.take() {
            self.write_binding(&command, Some(binding), false, cx)
        }
    }
    fn primary_binding(&mut self, key: &str, modifiers: Modifiers, cx: &mut Context<Self>) {
        if !self.capturing() {
            return;
        }
        let state = self.settings.keys.capture.as_mut().unwrap();
        let mouse = matches!(key, "Mouse4" | "Mouse5");
        let primary = match key {
            "space" | " " => "Space".into(),
            "backspace" => "Backspace".into(),
            "enter" => "Enter".into(),
            "tab" => "Tab".into(),
            "up" => "ArrowUp".into(),
            "down" => "ArrowDown".into(),
            "left" => "ArrowLeft".into(),
            "right" => "ArrowRight".into(),
            "cmd" | "alt" | "shift" | "control" | "ctrl" | "super" | "platform" | "function" => {
                return;
            }
            "Fn" | "Mouse4" | "Mouse5" => key.to_string(),
            other => other.to_ascii_uppercase(),
        };
        let modifiers = modifier_tags(
            modifiers,
            (!cfg!(target_os = "linux") && !mouse && state.command == Command::Record)
                .then(|| self.desktop.platform.modifier_sides()),
        );
        state.pending = Some(Binding { primary, modifiers });
        state.primary_down = true;
        if !cfg!(target_os = "linux") || mouse {
            self.finish_binding(cx)
        } else {
            cx.notify()
        }
    }
    pub fn fn_pressed(&mut self, cx: &mut Context<Self>) {
        self.primary_binding("Fn", Default::default(), cx)
    }
    pub fn capture_modifiers(
        &mut self,
        event: &ModifiersChangedEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.capturing() {
            return;
        }
        let m = event.modifiers;
        let state = self.settings.keys.capture.as_mut().unwrap();
        if !m.modified() {
            if !state.primary_down {
                self.finish_binding(cx)
            }
        } else if !state.primary_down
            && let Some(binding) = modifier_binding(m, &state.command, self.desktop.platform.modifier_sides())
            && state
                .pending
                .as_ref()
                .is_none_or(|v| v.modifiers.len() <= binding.modifiers.len())
        {
            state.pending = Some(binding);
            cx.notify()
        }
    }
    pub fn capture_released(&mut self, event: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.capturing() {
            return;
        }
        self.settings.keys.capture.as_mut().unwrap().primary_down = false;
        if !event.keystroke.modifiers.modified() {
            self.finish_binding(cx)
        }
        cx.stop_propagation();
    }
    pub fn capture_mouse(
        &mut self,
        event: &MouseDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.capturing() {
            return;
        }
        if let MouseButton::Navigate(button) = event.button {
            self.primary_binding(
                if button == NavigationDirection::Back {
                    "Mouse4"
                } else {
                    "Mouse5"
                },
                event.modifiers,
                cx,
            );
            cx.stop_propagation();
        }
    }
    pub(super) fn capture_binding(
        &mut self,
        command: Command,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.keys.suspension.strong_count() != 0 {
            return;
        }
        if let Err(e) = self.desktop.platform.capture_shortcuts(true) {
            self.settings.keys.error = Some((e.to_string().into(), true));
            cx.notify();
            return;
        }
        self.settings.keys.error = None;
        let suspension = Rc::new(Suspended(self.desktop.platform.clone()));
        self.settings.keys.suspension = Rc::downgrade(&suspension);
        let title = command.title(self);
        self.dialog(
            crate::actions::DialogSpec::new(
                title,
                self.t("settings.recording.comboRecordHint"),
                self.t("channelEditor.save"),
            ),
            w,
            cx,
            |s, _, _, cx| s.finish_binding(cx),
        );
        let id = self.modal_id();
        self.settings.keys.capture = Some(Capture {
            dialog: id,
            command,
            pending: None,
            primary_down: false,
        });
        let blur = cx.observe_window_activation(w, move |s, w, cx| {
            if !w.is_window_active() && s.capturing() && s.modal_id() == id {
                s.cancel_dialog(w, cx)
            }
        });
        let focus = w.window_handle().window_id();
        let view = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, w, cx| {
            if w.window_handle().window_id() != focus {
                return;
            }
            let _ = view.update(cx, |s, cx| {
                if !s.capturing() || s.modal_id() != id {
                    return;
                }
                cx.stop_propagation();
                if event.keystroke.key == "escape" {
                    s.cancel_dialog(w, cx)
                } else {
                    s.primary_binding(&event.keystroke.key, event.keystroke.modifiers, cx)
                }
            });
        });
        self.on_cancel(move || drop((keys, blur, suspension)));
        self.dialog_content(|s, _| {
            let v = s.settings.keys.capture.as_ref().unwrap();
            let binding = v
                .pending
                .as_ref()
                .map(|value| s.lang.shortcut(value))
                .unwrap_or_else(|| "…".into());
            let p = s.p;
            col()
                .gap(dp(12.))
                .child(
                    row()
                        .justify_center()
                        .p(dp(16.))
                        .bg(p.card)
                        .rounded(radius::inner(radius::DIALOG, 20.))
                        .child(label(binding, 18., p.ink).font_weight(FontWeight::SEMIBOLD)),
                )
                .child(paragraph(
                    format!("Esc · {}", s.t("common.cancel")),
                    12.,
                    p.muted,
                ))
                .when(cfg!(windows) && v.command == Command::Record, |d| {
                    d.child(paragraph(
                        s.t("settings.recording.mouseSideHint"),
                        12.,
                        p.muted,
                    ))
                })
        });
    }

    fn keycap(&self, text: impl Into<SharedString>, muted: bool) -> Div {
        let p = self.p;
        row()
            .justify_center()
            .flex_shrink_0()
            .min_w(dp(28.))
            .h(dp(28.))
            .px(dp(8.))
            .rounded(radius::inner(radius::LG, 8.))
            .border_1()
            .border_color(if muted { p.line } else { p.line_strong() })
            .bg(if muted { p.surface } else { p.bg })
            .when(!muted, |d| d.shadow_xs())
            .child(
                label(text, 12.5, if muted { p.muted } else { p.ink })
                    .font_weight(FontWeight::MEDIUM),
            )
    }

    fn shortcut_row(
        &self,
        index: usize,
        command: Command,
        title: SharedString,
        binding: Option<&Binding>,
        divider: bool,
        cx: &Context<Self>,
    ) -> Div {
        #[derive(Clone, Copy)]
        enum Action {
            Rebind,
            Reset,
            Disable,
        }
        let p = self.p;
        let assigned = binding.is_some();
        let default = command.default_binding(self.desktop.core.platform_profile());
        let can_reset = default.as_ref().is_some_and(|d| binding != Some(d));
        let group_name = SharedString::from(format!("shortcut-row-{index}"));
        let stacked = self.prefs.stacked_row_layout || self.size.width < 830.;

        let mut entries = vec![MenuEntry::new(
            Action::Rebind,
            "keyboard",
            self.t("desktop.rebindShortcut"),
        )];
        if can_reset {
            entries.push(MenuEntry::new(
                Action::Reset,
                "refresh",
                self.t("uiRefinement.reset"),
            ));
        }
        if assigned {
            let disable_key = if command.group() == 2 && matches!(command, Command::Style(_)) {
                "settings.shortcuts.stylePackRemove"
            } else {
                "settings.shortcuts.disable"
            };
            entries.push(
                MenuEntry::new(Action::Disable, "x", self.t(disable_key))
                    .divider(true)
                    .danger(true),
            );
        }

        let menu_cmd = command.clone();
        let menu_default = default.clone();
        let hover_group = group_name.clone();
        let action_hint = self.t("desktop.shortcutActions");
        let more_menu = self.custom_action_menu(
            ("shortcut-actions", index).into(),
            action_hint.clone(),
            entries,
            cx,
            move |open| {
                p.control(("shortcut-more", index))
                    .size(dp(28.))
                    .rounded(radius::inner(radius::LG, 8.))
                    .when_else(
                        open,
                        |d| d.opacity(1.).bg(p.hover),
                        |d| d.opacity(0.45).group_hover(hover_group, |s| s.opacity(1.)),
                    )
                    .child(icon("more", 15., p.secondary))
                    .hover_label(action_hint)
            },
            move |s, action, w, cx| match action {
                Action::Rebind => s.capture_binding(menu_cmd.clone(), w, cx),
                Action::Reset => {
                    if let Some(value) = menu_default.clone() {
                        s.write_binding(&menu_cmd, Some(value), true, cx)
                    }
                }
                Action::Disable => s.write_binding(&menu_cmd, None, true, cx),
            },
        );

        let parts = binding
            .map(|b| self.lang.shortcut_parts(b))
            .unwrap_or_default();
        let edit = command.clone();
        let key_trigger = row()
            .id(("record-binding", index))
            .named(if parts.is_empty() {
                self.t("uiRefinement.unassigned")
            } else {
                SharedString::from(self.lang.shortcut(binding.unwrap()))
            })
            .gap(dp(4.))
            .rounded(radius::inner(radius::LG, 8.))
            .cursor_pointer()
            .flex_shrink_0()
            .hover(|d| d.opacity(0.82))
            .active(|d| d.opacity(0.62))
            .when_else(
                parts.is_empty(),
                |d| d.child(self.keycap(self.t("uiRefinement.unassigned"), true)),
                |d| d.children(parts.into_iter().map(|part| self.keycap(part, false))),
            )
            .on_press(self.click(cx, move |s, w, cx| s.capture_binding(edit.clone(), w, cx)));

        let controls = row()
            .gap(dp(8.))
            .justify_end()
            .flex_shrink_0()
            .child(more_menu)
            .child(key_trigger);

        div()
            .group(group_name)
            .flex()
            .flex_col()
            .w_full()
            .flex_shrink_0()
            .when(divider, |d| {
                d.child(
                    div()
                        .w_full()
                        .h(px(1.))
                        .px(dp(12.))
                        .child(div().size_full().bg(p.line.opacity(0.65))),
                )
            })
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .w_full()
                    .min_h(dp(50.))
                    .px(dp(12.))
                    .py(dp(8.))
                    .gap(dp(if stacked { 8. } else { 16. }))
                    .rounded(radius::inner(radius::CARD, 12.))
                    .hover(move |d| d.bg(p.surface.opacity(0.75)))
                    .when_else(
                        stacked,
                        |d| d.flex_col().items_start(),
                        |d| d.flex_row().items_center().justify_between(),
                    )
                    .child(
                        label(title, 14., p.ink)
                            .min_w_0()
                            .whitespace_normal()
                            .when_else(stacked, |d| d.w_full(), |d| d.flex_1()),
                    )
                    .child(
                        row()
                            .min_w_0()
                            .justify_end()
                            .when(stacked, |d| d.w_full())
                            .child(controls),
                    ),
            )
    }

    fn readonly_shortcut_row(&self, title: SharedString, hint: SharedString, divider: bool) -> Div {
        let p = self.p;
        let stacked = self.prefs.stacked_row_layout || self.size.width < 830.;
        div()
            .flex()
            .flex_col()
            .w_full()
            .flex_shrink_0()
            .when(divider, |d| {
                d.child(
                    div()
                        .w_full()
                        .h(px(1.))
                        .px(dp(12.))
                        .child(div().size_full().bg(p.line.opacity(0.65))),
                )
            })
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .w_full()
                    .min_h(dp(50.))
                    .px(dp(12.))
                    .py(dp(8.))
                    .gap(dp(if stacked { 8. } else { 16. }))
                    .rounded(radius::inner(radius::CARD, 12.))
                    .when_else(
                        stacked,
                        |d| d.flex_col().items_start(),
                        |d| d.flex_row().items_center().justify_between(),
                    )
                    .child(
                        label(title, 14., p.text)
                            .min_w_0()
                            .whitespace_normal()
                            .when_else(stacked, |d| d.w_full(), |d| d.flex_1()),
                    )
                    .child(
                        row()
                            .justify_end()
                            .when(stacked, |d| d.w_full())
                            .child(self.keycap(hint, true)),
                    ),
            )
    }

    pub(super) fn shortcuts_page(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        use Command::*;
        let search = self.input_search(
            "settings-filter",
            self.t("uiRefinement.shortcutsSearch"),
            w,
            cx,
        );
        let query = super::normalized(self.input_value("settings-filter", cx).trim());
        let p = self.p;
        let filter = &self.settings.keys;
        let categories = [
            "uiRefinement.all",
            "uiRefinement.recording",
            "uiRefinement.styles",
            "uiRefinement.system",
        ];
        let statuses = [
            "uiRefinement.all",
            "uiRefinement.assigned",
            "uiRefinement.unassigned",
        ];
        let matches = |group: usize, assigned: bool, terms: &str| {
            (filter.category == 0 || filter.category == group)
                && (filter.status == 0 || (filter.status == 1) == assigned)
                && super::normalized(terms).contains(&query)
        };
        let stacked = self.prefs.stacked_row_layout || self.size.width < 830.;
        let tabs = |keys: &[&'static str], category: bool| {
            col()
                .when(stacked, |d| {
                    d.flex_row().items_center().flex_wrap().w_full()
                })
                .gap(dp(3.))
                .child(
                    label(
                        self.t(if category {
                            "uiRefinement.category"
                        } else {
                            "uiRefinement.status"
                        }),
                        12.,
                        p.muted,
                    )
                    .px(dp(10.))
                    .mb(dp(4.)),
                )
                .children(keys.iter().enumerate().map(|(i, key)| {
                    let selected = i
                        == if category {
                            filter.category
                        } else {
                            filter.status
                        };
                    p.control((if category { "category" } else { "status" }, i))
                        .tab(self.t(key), selected)
                        .h(dp(34.))
                        .px(dp(10.))
                        .justify_start()
                        .when(selected, |d| d.bg(p.active).text_color(p.ink))
                        .child(self.t(key))
                        .on_press(self.click(cx, move |s, _, cx| {
                            if category {
                                s.settings.keys.category = i
                            } else {
                                s.settings.keys.status = i
                            }
                            cx.notify();
                        }))
                }))
        };
        let mut commands = vec![Record, Translation];
        if !cfg!(target_os = "linux") {
            commands.push(Skip)
        }
        commands.extend([Note, Selection, Previous, Show]);
        commands.extend(
            self.prefs
                .style_pack_hotkeys
                .iter()
                .map(|item| Style(item.pack_id.clone())),
        );
        let total = commands.len() + if cfg!(target_os = "macos") { 2 } else { 1 };
        let mut count = 0;
        let mut has_rows = false;
        let mut list = self
            .group_card("")
            .p(dp(12.))
            .w_full();
        for (index, command) in commands.into_iter().enumerate() {
            let binding = command.value(&self.prefs);
            let label = command.title(self);
            let display = binding
                .map(|b| SharedString::from(self.lang.shortcut(b)))
                .unwrap_or_else(|| self.t("uiRefinement.unassigned"));
            let extra = if command == Skip {
                self.t("settings.shortcuts.skipAutoStylePicker")
            } else {
                SharedString::default()
            };
            let keys = binding
                .map(|b| format!("{} {}", b.primary, b.modifiers.join(" ")))
                .unwrap_or_default();
            if !matches(
                command.group(),
                binding.is_some(),
                &format!(
                    "{label} {} {display} {keys} {extra}",
                    if command == Record {
                        self.t("settings.shortcuts.recordBase")
                    } else {
                        SharedString::default()
                    }
                ),
            ) {
                continue;
            }
            let title = if command == Record {
                format_record_shortcut_title(self.lang, self.prefs.hotkey.mode)
            } else {
                label
            };
            count += 1;
            list = list.child(self.shortcut_row(
                index,
                command.clone(),
                title,
                binding,
                has_rows,
                cx,
            ));
            has_rows = true;
            if command == Skip {
                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .flex_shrink_0()
                        .child(
                            div()
                                .w_full()
                                .h(px(1.))
                                .px(dp(12.))
                                .child(div().size_full().bg(p.line.opacity(0.65))),
                        )
                        .child(
                            self.switch_row(
                                "/skipAutoStylePickerEnabled",
                                "settings.shortcuts.skipAutoStylePicker",
                                "",
                                self.prefs.skip_auto_style_picker_enabled,
                                cx,
                            )
                            .px(dp(12.)),
                        ),
                );
            }
        }
        for (title, hint) in [
            ("settings.shortcuts.cancel", "Esc".into()),
            (
                "settings.shortcuts.confirm",
                self.t("settings.shortcuts.confirmHint"),
            ),
        ] {
            if !cfg!(target_os = "macos") && title == "settings.shortcuts.confirm" {
                continue;
            }
            if matches(3, true, &format!("{} {hint}", self.t(title))) {
                count += 1;
                list = list.child(self.readonly_shortcut_row(self.t(title), hint, has_rows));
                has_rows = true;
            }
        }
        if count == 0 {
            let raw_query = self.input_value("settings-filter", cx);
            let trimmed = raw_query.trim();
            let title = if !trimmed.is_empty() {
                self.lang.fmt(
                    "emptyStates.noResults.shortcutsQueryTitle",
                    &[("query", trimmed.to_owned())],
                )
            } else {
                self.t("emptyStates.noResults.shortcutsTitle")
            };
            list = list.child(
                div().p(dp(8.)).child(
                    self.empty_state(
                        "shortcuts-no-results",
                        EmptySize::Row,
                        EmptyKind::NoResults,
                        title,
                    )
                    .primary(EmptyAction::new(
                        "clear-shortcuts-filter",
                        self.t("emptyStates.clearFilters"),
                        self.click(cx, |s, _, cx| {
                            s.reset_input("settings-filter");
                            s.settings.keys.category = 0;
                            s.settings.keys.status = 0;
                            cx.notify();
                        }),
                    )),
                ),
            );
        }
        if matches!(filter.category, 0 | 2) {
            let packs: Vec<_> = self
                .styles
                .iter()
                .filter(|pack| {
                    !self
                        .prefs
                        .style_pack_hotkeys
                        .iter()
                        .any(|entry| entry.pack_id == pack.id)
                })
                .collect();
            if !packs.is_empty() {
                let options = packs
                    .iter()
                    .map(|item| (self.style_label(item), false))
                    .collect();
                let ids: Vec<_> = packs.iter().map(|item| item.id.clone()).collect();
                let add = self.picker(
                    "add-pack-binding",
                    format!("+ {}", self.t("settings.shortcuts.stylePackAdd")),
                    options,
                    cx,
                    move |s, i, w, cx| s.capture_binding(Style(ids[i].clone()), w, cx),
                );
                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .flex_shrink_0()
                        .when(has_rows, |d| {
                            d.child(
                                div()
                                    .w_full()
                                    .h(px(1.))
                                    .px(dp(12.))
                                    .child(div().size_full().bg(p.line.opacity(0.65))),
                            )
                        })
                        .child(
                            self.setting(
                                "settings.shortcuts.stylePackTitle",
                                "settings.shortcuts.stylePackDesc",
                                add,
                            )
                            .px(dp(12.)),
                        ),
                );
            }
        }
        let right_column = col()
            .when_else(
                stacked,
                |d| d.flex_none().w_full(),
                |d| d.flex_1().min_w_0(),
            )
            .gap(dp(10.))
            .child(crate::motion::Disclosure {
                id: "shortcuts-error".into(),
                body: self.settings.keys.error.clone().map(|(err, perm)| {
                    div()
                        .flex()
                        .w_full()
                        .min_w_0()
                        .p(dp(12.))
                        .gap(dp(10.))
                        .rounded(radius::inner(radius::CARD, 16.))
                        .bg(p.red.opacity(0.08))
                        .when_else(
                            stacked,
                            |d| d.flex_col().items_start(),
                            |d| d.flex_row().items_start().justify_between(),
                        )
                        .child(
                            paragraph(err, 13., p.red)
                                .when_else(stacked, |d| d.w_full(), |d| d.flex_1()),
                        )
                        .when(perm, |d| {
                            d.child(
                                p.button("shortcuts-open-perms", self.t("desktop.openPermissions"))
                                    .flex_shrink_0()
                                    .on_press(self.click(cx, |s, _, cx| {
                                        s.route_settings("privacy", "", cx)
                                    })),
                            )
                        })
                }),
            })
            .child(crate::motion::Disclosure {
                id: "shortcuts-host-error".into(),
                body: self.hotkey_issue_banner(false, cx),
            })
            .child(list)
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .px(dp(12.))
                    .child(paragraph(self.t("uiRefinement.shortcutHint"), 12., p.muted)),
            );
        col()
            .gap(dp(16.))
            .child(
                row()
                    .gap(dp(12.))
                    .flex_shrink_0()
                    .child(div().flex_1().child(search))
                    .child(
                        p.numeric(format!("{count} / {total}"), 13., p.muted)
                            .min_w(dp(54.))
                            .justify_end()
                            .flex_shrink_0(),
                    ),
            )
            .child(
                row()
                    .when(stacked, |d| d.flex_col().w_full())
                    .items_start()
                    .gap(dp(14.))
                    .flex_shrink_0()
                    .child(
                        col()
                            .when_else(
                                stacked,
                                |d| d.w_full(),
                                |d| d.w(dp(if self.size.width < 1050. { 144. } else { 178. })),
                            )
                            .flex_shrink_0()
                            .gap(dp(if stacked { 6. } else { 18. }))
                            .child(tabs(&categories, true))
                            .child(tabs(&statuses, false)),
                    )
                    .child(right_column),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::format_record_shortcut_title;
    use openless_core::HotkeyMode;

    #[test]
    fn record_shortcut_label_does_not_stutter_across_locales_or_modes() {
        for &(code, _) in crate::locale::LANGUAGES {
            let lang = crate::locale::Language::new(code);
            let base = lang.t("settings.shortcuts.recordBase");
            assert!(!base.is_empty());
            for mode in [HotkeyMode::Auto, HotkeyMode::Hold, HotkeyMode::Toggle] {
                let title = format_record_shortcut_title(lang, mode);
                assert!(title.starts_with(base.as_ref()), "{code}: {title}");
                let lower = title.to_lowercase();
                assert_eq!(
                    lower.matches("start / stop").count(),
                    usize::from(code == "en" && mode == HotkeyMode::Toggle),
                    "{code} {mode:?}: {title}"
                );
            }
        }
    }
}
