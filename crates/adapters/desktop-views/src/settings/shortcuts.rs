use super::*;
use openless_facade::{
    dictation::{Gesture, Key, Shortcut, Side},
    lifecycle::HotkeyAction,
};

#[derive(Default)]
pub(super) struct Keys {
    query: String,
    filter: u8,
    category: u8,
    draft: Option<Shortcut>,
    capturing: bool,
}
fn title(action: HotkeyAction) -> &'static str {
    use HotkeyAction::*;
    match action {
        Dictation => "settings.shortcuts.startStop",
        Translation => "translation.title",
        Qa => "qa.compact.answer",
        SwitchStyle => "settings.shortcuts.switchStyle",
        OpenApp => "settings.shortcuts.openApp",
        QuickNote => "settings.shortcuts.quickNote",
        SelectionVoice => "history.selectionVoiceEdit",
        SelectionPolish => "settings.selectionPolish.title",
        SkipAutoStyle => "settings.shortcuts.skipAutoStyle",
        LessComputerVoice => "settings.shortcuts.computerVoice",
        LessComputerPanel => "settings.shortcuts.computerPanel",
        LessComputerQuick => "settings.shortcuts.computerQuick",
        StylePack(_) => "settings.shortcuts.stylePackTitle",
    }
}
fn chord(u: &Ui, keys: &[Key]) -> String {
    keys.iter()
        .map(|key| {
            let (name, side) = match key {
                Key::Control(side) => ("shortcut.control", side),
                Key::Meta(side) => ("shortcut.meta", side),
                Key::Shift(side) => ("shortcut.shift", side),
                Key::Alt(side) => ("shortcut.alt", side),
                Key::Escape => return u.t("shortcut.escape"),
                Key::FinishRecording => return String::new(),
                Key::Named(name) => return name.clone(),
            };
            u.fmt(
                if *side == Side::Left {
                    "shortcut.left"
                } else {
                    "shortcut.right"
                },
                &[("key", u.t(name))],
            )
        })
        .collect::<Vec<_>>()
        .join(" + ")
}
fn gesture(value: Gesture) -> &'static str {
    match value {
        Gesture::Hold => "settings.recording.modeHold",
        Gesture::Toggle => "settings.recording.modeToggle",
        Gesture::DoubleTap => "settings.recording.doubleTap",
    }
}

impl Desktop {
    pub(crate) fn bound_shortcut(&self, action: HotkeyAction) -> Option<&Shortcut> {
        self.preferences()?
            .settings
            .capture
            .shortcuts
            .iter()
            .find(|(a, s)| *a == action && !s.chord.contains(&Key::FinishRecording))
            .map(|(_, s)| s)
    }
    pub(crate) fn shortcut_label(&self, u: &Ui, action: HotkeyAction) -> String {
        self.bound_shortcut(action)
            .map(|s| chord(u, &s.chord))
            .unwrap_or_else(|| u.t("uiRefinement.unassigned"))
    }
    pub(crate) fn shortcut_button(&self, u: &Ui, action: HotkeyAction) -> Control {
        let label = if let HotkeyAction::StylePack(id) = action {
            self.library
                .iter()
                .flat_map(|l| &l.styles)
                .find(|p| p.id == id)
                .map(|p| p.document.name.clone())
                .unwrap_or_else(|| u.t(title(action)))
        } else {
            u.t(title(action))
        };
        let style = if let HotkeyAction::StylePack(id) = action {
            Some(id)
        } else {
            None
        };
        let keycap = |key: String| {
            u.text(key, 12., Weight::Medium, u.p.secondary)
                .line(18.)
                .pad(5., 8.)
                .height(28.)
                .round(8.)
                .fill(u.p.background)
                .style(|l| l.min_width = Some(28.))
        };
        let mut caps = Vec::new();
        if let Some(binding) = self.bound_shortcut(action) {
            caps.push(u.text(
                u.t(gesture(binding.gesture)),
                12.,
                Weight::Regular,
                u.p.muted,
            ));
            caps.extend(
                binding
                    .chord
                    .iter()
                    .map(|key| keycap(chord(u, std::slice::from_ref(key)))),
            );
        } else {
            caps.push(keycap(u.t("uiRefinement.unassigned")))
        }
        let mut children = vec![
            u.text(&label, 14., Weight::Medium, u.p.ink).grow().lines(2),
            u.row(caps).gap(4.),
        ];
        if u.env.width < 830.
            || self
                .preferences()
                .is_some_and(|p| p.settings.desktop.stacked_row_layout)
        {
            children[0].layout.grow = false;
            u.tap(
                (title(action), style),
                label,
                Kind::ActionGroup(Axis::Column, children),
                move |d| d.shortcut_dialog(action),
            )
            .gap(6.)
            .align(Align::Start)
            .pad(6., 0.)
        } else {
            u.tap(
                (title(action), style),
                label,
                Kind::ActionGroup(Axis::Row, children),
                move |d| d.shortcut_dialog(action),
            )
            .gap(8.)
            .align(Align::Center)
            .height(42.)
        }
    }
    fn shortcut_more(&mut self, action: HotkeyAction, anchor: Id) {
        self.dialog("desktop.shortcutActions", move |d, u| {
            let mut choices = vec![u.button("desktop.rebindShortcut", Button::Ghost, move |d| {
                d.cancel_dialog();
                d.shortcut_dialog(action)
            })];
            if let Some(default) = u.env.resources.default_shortcut(action) {
                choices.push(u.button("uiRefinement.reset", Button::Ghost, move |d| {
                    d.save_shortcut(action, Some(default.clone()))
                }))
            }
            if d.bound_shortcut(action).is_some() {
                choices.push(u.button(
                    if matches!(action, HotkeyAction::StylePack(_)) {
                        "settings.shortcuts.stylePackRemove"
                    } else {
                        "settings.shortcuts.disable"
                    },
                    Button::Destructive,
                    move |d| d.save_shortcut(action, None),
                ))
            }
            choices
        });
        self.present_as(DialogStyle::Popover {
            anchor,
            width: 256.,
        });
    }
    fn shortcut_dialog(&mut self, action: HotkeyAction) {
        self.settings.shortcuts.draft =
            Some(self.bound_shortcut(action).cloned().unwrap_or(Shortcut {
                chord: vec![],
                gesture: Gesture::Toggle,
            }));
        self.dialog_with_cancel(
            title(action),
            move |d, u| {
                let Some(draft) = &d.settings.shortcuts.draft else {
                    return vec![];
                };
                let mut controls = vec![
                    u.heading("settings.recording.comboRecordHint"),
                    u.document(chord(u, &draft.chord)),
                    u.button("settings.shortcuts.recordBase", Button::Secondary, |d| {
                        d.settings.shortcuts.capturing = true;
                        d.effects.push(Effect::CaptureShortcut);
                    })
                    .active_if(!d.settings.shortcuts.capturing),
                    u.picker(
                        "settings.recording.modeLabel",
                        [Gesture::Hold, Gesture::Toggle, Gesture::DoubleTap]
                            .into_iter()
                            .map(|g| (g, u.t(gesture(g))))
                            .collect(),
                        &draft.gesture,
                        |d, v| {
                            if let Some(shortcut) = d.settings.shortcuts.draft.as_mut() {
                                shortcut.gesture = v
                            }
                        },
                    ),
                ];
                if d.bound_shortcut(action).is_some() {
                    controls.push(u.button(
                        "settings.shortcuts.disable",
                        Button::Destructive,
                        move |d| d.save_shortcut(action, None),
                    ));
                }
                controls.push(u.footer(vec![
                        u.button("common.cancel", Button::Secondary, Desktop::cancel_dialog),
                        u.button("channelEditor.save", Button::Primary, move |d| {
                            d.save_shortcut(action, d.settings.shortcuts.draft.clone())
                        })
                        .active_if(!draft.chord.is_empty() && !d.settings.shortcuts.capturing),
                    ]));
                controls
            },
            |d| {
                if d.settings.shortcuts.capturing {
                    d.effects.push(Effect::CancelCapture)
                }
                d.settings.shortcuts.capturing = false;
                d.settings.shortcuts.draft = None;
            },
        )
    }
    fn save_shortcut(&mut self, action: HotkeyAction, next: Option<Shortcut>) {
        self.cancel_dialog();
        self.edit_preferences(move |p| {
            p.capture.shortcuts.retain(|(a, _)| *a != action);
            if let Some(value) = next {
                p.capture.shortcuts.push((action, value))
            }
        })
    }
    pub(crate) fn bind_chord(&mut self, keys: Vec<Key>) {
        let state = &mut self.settings.shortcuts;
        if state.capturing
            && !keys.contains(&Key::FinishRecording)
            && let Some(draft) = &mut state.draft
        {
            draft.chord = keys;
            state.capturing = false;
        }
    }
    pub(super) fn shortcuts(&self, u: &Ui) -> Vec<Control> {
        use HotkeyAction::*;
        let state = &self.settings.shortcuts;
        let compact = u.env.width < 940.;
        let filter = u
            .picker(
                "uiRefinement.status",
                vec![
                    (0, u.t("uiRefinement.all")),
                    (1, u.t("uiRefinement.assigned")),
                    (2, u.t("uiRefinement.unassigned")),
                ],
                &state.filter,
                |d, v| d.settings.shortcuts.filter = v,
            )
            .width(if compact { 144. } else { 178. })
            .style(|l| l.hide_label = true);
        let search = u
            .field("uiRefinement.shortcutsSearch", &state.query, |d, q| {
                d.settings.shortcuts.query = q
            })
            .grow();
        let categories = [
            "uiRefinement.all",
            "uiRefinement.recording",
            "uiRefinement.styles",
            "uiRefinement.system",
        ];
        let items = categories
            .into_iter()
            .enumerate()
            .map(|(i, key)| {
                let id = i as u8;
                u.tap(
                    ("key-category", id),
                    u.t(key),
                    if compact {
                        Kind::Segment {
                            active: state.category == id,
                            compact: true,
                        }
                    } else {
                        icon_kind("", state.category == id, false)
                    },
                    move |d| d.settings.shortcuts.category = id,
                )
                .height(34.)
            })
            .collect::<Vec<_>>();
        let mut rows = vec![];
        let query = state.query.to_lowercase();
        let styles = self
            .library
            .iter()
            .flat_map(|l| &l.styles)
            .map(|s| StylePack(s.id))
            .filter(|&a| self.bound_shortcut(a).is_some());
        let actions = [
            Dictation,
            Translation,
            Qa,
            QuickNote,
            SelectionPolish,
            SelectionVoice,
            SkipAutoStyle,
            SwitchStyle,
            OpenApp,
            LessComputerVoice,
            LessComputerPanel,
            LessComputerQuick,
        ]
        .into_iter()
        .chain(styles);
        for (i, action) in actions.enumerate() {
            let group = match action {
                SkipAutoStyle | SwitchStyle | StylePack(_) => 2,
                OpenApp | LessComputerVoice | LessComputerPanel | LessComputerQuick => 3,
                _ => 1,
            };
            if state.category != 0 && state.category != group {
                continue;
            }
            let assigned = self.bound_shortcut(action).is_some();
            if state.filter != 0 && (state.filter == 1) != assigned {
                continue;
            }
            let named = self.shortcut_button(u, action);
            if !named.label.to_lowercase().contains(&query)
                && !self
                    .shortcut_label(u, action)
                    .to_lowercase()
                    .contains(&query)
            {
                continue;
            }
            if !rows.is_empty() {
                rows.push(u.divider())
            }
            let more = u
                .icon(
                    ("shortcut-more", i),
                    "desktop.shortcutActions",
                    "more",
                    move |d| d.shortcut_more(action, identity(("shortcut-more", i))),
                )
                .size(28., 28.)
                .tooltip(u.t("desktop.shortcutActions"));
            rows.push(
                u.row(vec![named.grow(), more])
                    .gap(8.)
                    .pad(4., 12.)
                    .style(|l| l.min_height = Some(50.)),
            );
        }
        if matches!(state.category, 0 | 3) && state.filter != 2 && query.is_empty() {
            for (key, hint) in [
                ("settings.shortcuts.cancel", "shortcut.escape"),
                (
                    "settings.shortcuts.confirm",
                    "settings.shortcuts.confirmHint",
                ),
            ] {
                rows.push(u.divider());
                rows.push(
                    u.row(vec![u.label(key).grow(), u.hint(hint)])
                        .pad(8., 12.)
                        .style(|l| l.min_height = Some(50.)),
                )
            }
        }
        if matches!(state.category, 0 | 2) && state.filter != 1 && query.is_empty() {
            let choices = self
                .library
                .iter()
                .flat_map(|l| &l.styles)
                .filter(|s| self.bound_shortcut(StylePack(s.id)).is_none())
                .map(|s| (s.id, s.document.name.clone()))
                .collect::<Vec<_>>();
            if !choices.is_empty() {
                rows.push(u.divider());
                rows.push(
                    u.choice(
                        "style-shortcut",
                        "settings.shortcuts.stylePackAdd",
                        choices,
                        None,
                        |d, id| d.shortcut_dialog(StylePack(id)),
                    )
                    .pad(10., 12.)
                    .style(|l| l.hide_label = true),
                );
            }
        }
        if rows.is_empty() {
            rows.push(u.hint("emptyStates.noResults.shortcutsTitle"));
            rows.push(u.button("emptyStates.clearFilters", Button::Ghost, |d| {
                d.settings.shortcuts = Default::default()
            }))
        }
        let list = u.card(rows).gap(0.).pad(12., 12.);
        let content = if compact {
            u.col(vec![u.segments(items), list])
        } else {
            u.row(vec![u.col(items).width(144.).gap(3.), list.grow()])
                .gap(16.)
                .align(Align::Start)
        };
        vec![
            u.row(vec![search, filter]),
            content,
            u.row(vec![
                u.hint("uiRefinement.shortcutHint").grow(),
                u.button("desktop.openPermissions", Button::Secondary, |d| {
                    d.settings_route(Privacy)
                }),
            ]),
        ]
    }
}
