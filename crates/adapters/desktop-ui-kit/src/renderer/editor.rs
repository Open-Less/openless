use super::{
    gpui::{Context, Entity, EntityInputHandler, Focusable, Subscription, Window},
    gpui_component::input::{Input as NativeInput, InputEvent, InputState},
    *,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Single,
    Password,
    Multiline(usize),
    Selection(usize),
    Filter,
}

pub(super) struct Editor {
    state: Entity<InputState>,
    _events: Subscription,
    external: String,
    observed: String,
    hint: String,
    mode: Mode,
    _focus: Subscription,
}
impl Editor {
    fn composing(&self, window: &mut Window, cx: &mut Context<Surface>) -> bool {
        self.state.update(cx, |input, cx| {
            input.marked_text_range(window, cx).is_some()
        })
    }
}
impl Surface {
    pub(super) fn composing(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.ui
            .focused()
            .and_then(|id| self.editors.get(&id))
            .is_some_and(|editor| editor.composing(window, cx))
    }
    pub(super) fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prepare_movie(window, cx);
        fn editors<'a>(items: &'a [Control], out: &mut Vec<&'a Control>) {
            for control in items {
                if control.kind.editable() {
                    out.push(control);
                }
                editors(control.children(), out);
            }
        }
        fn scrolls(items: &[Control], ids: &mut Vec<Id>) {
            for item in items {
                if item.layout.scroll {
                    ids.push(item.id);
                }
                scrolls(item.children(), ids);
            }
        }
        let mut ids = Vec::new();
        scrolls(&self.ui.scene.body, &mut ids);
        if let Some(dialog) = &self.ui.scene.dialog {
            scrolls(&dialog.body, &mut ids);
        }
        self.scrolls.retain(|id, _| ids.contains(id));
        for id in ids {
            self.scrolls.entry(id).or_default();
        }
        let target = self.ui.reveal_target();
        if self.revealed != target {
            self.revealed = target;
            self.reveal = self.revealed.map(|id| reveal::Reveal::new(id, &self.ui));
        }
        let mut fields = Vec::new();
        editors(&self.ui.scene.body, &mut fields);
        if let Some(dialog) = &self.ui.scene.dialog {
            editors(&dialog.body, &mut fields);
        }
        self.editors
            .retain(|id, _| fields.iter().any(|c| c.id == *id));
        for field in fields {
            let id = field.id;
            let mode = match &field.kind {
                Kind::Password { .. } => Mode::Password,
                Kind::Multiline { rows, .. } => Mode::Multiline(*rows),
                Kind::DiffEditor { rows, .. } => Mode::Selection(*rows),
                Kind::Dropdown { .. } => Mode::Filter,
                _ => Mode::Single,
            };
            let (value, hint) = match &field.kind {
                Kind::DiffEditor { value, .. } => (value.as_str(), ""),
                Kind::Password { value, placeholder }
                | Kind::Multiline {
                    value, placeholder, ..
                }
                | Kind::TextInput { value, placeholder } => (value.as_str(), placeholder.as_str()),
                Kind::Dropdown { choices, selected } => {
                    let current = selected.and_then(|i| choices.get(i).map(String::as_str));
                    (
                        self.ui.search(id).map(|s| s.0).or(current).unwrap_or(""),
                        current.unwrap_or(&field.label),
                    )
                }
                _ => continue,
            };
            if self.editors.get(&id).is_some_and(|e| e.mode != mode) {
                self.editors.remove(&id);
            }
            let editor = self.editors.entry(id).or_insert_with(|| {
                let state = cx.new(|cx| {
                    let state = InputState::new(window, cx).placeholder(hint.to_owned());
                    let state = match mode {
                        Mode::Password => state.masked(true),
                        Mode::Multiline(rows) | Mode::Selection(rows) => {
                            state.multi_line(true).rows(rows.max(1))
                        }
                        _ => state,
                    };
                    state.default_value(value.to_owned())
                });
                let events = cx.subscribe_in(
                    &state,
                    window,
                    move |this, state, event: &InputEvent, window, cx| match event {
                        InputEvent::Change => {
                            let Some(editor) = this.editors.get_mut(&id) else {
                                return;
                            };
                            if editor.composing(window, cx) {
                                return;
                            }
                            let value = state.read(cx).value().to_string();
                            if editor.observed != value {
                                editor.observed.clone_from(&value);
                                this.send(Input::Edit(id, value), window, cx);
                            }
                        }
                        InputEvent::PressEnter { .. }
                            if !matches!(mode, Mode::Multiline(_) | Mode::Selection(_))
                                && !this.composing(window, cx) =>
                        {
                            this.send(Input::Key(Key::Enter), window, cx)
                        }
                        _ => {}
                    },
                );
                let focus =
                    cx.on_focus(&state.focus_handle(cx), window, move |this, window, cx| {
                        if this.ui.focused() != Some(id) {
                            this.send(Input::Press(id), window, cx);
                        }
                    });
                Editor {
                    _focus: focus,
                    hint: hint.to_owned(),
                    mode,
                    observed: value.to_owned(),
                    state,
                    _events: events,
                    external: value.to_owned(),
                }
            });
            if editor.hint != hint {
                editor.hint = hint.to_owned();
                editor.state.update(cx, |input, cx| {
                    input.set_placeholder(hint.to_owned(), window, cx)
                });
            }
            // Never rewrite a composing editor during an unrelated update.
            if editor.external != value && !editor.composing(window, cx) {
                editor.observed = value.to_owned();
                editor.external = value.to_owned();
                if editor.state.read(cx).value().as_ref() != value {
                    editor.state.update(cx, |input, cx| {
                        input.set_value(value.to_owned(), window, cx)
                    });
                }
            }
        }
        if self.focusable {
            if let Some(editor) = self.ui.focused().and_then(|id| self.editors.get(&id)) {
                window.focus(&editor.state.focus_handle(cx));
            } else {
                window.focus(&self.focus);
            }
        }
    }
    pub(super) fn field(&self, id: Id, enabled: bool, cx: &mut Context<Self>) -> gpui::AnyElement {
        let editor = &self.editors[&id];
        let input = NativeInput::new(&editor.state).disabled(!enabled);
        let input = match editor.mode {
            // A fixed-row GPUI editor needs its own viewport height. The
            // released form uses 36pt for one line and 21pt per extra line.
            Mode::Multiline(rows) => {
                let height = 36. + rows.saturating_sub(1) as f32 * 21.;
                input.h(gpui::px(self.ui.scene.scale.points(height)))
            }
            Mode::Selection(_) => input.h_full(),
            Mode::Single | Mode::Password | Mode::Filter => input,
        };
        div()
            .id(("editor", id))
            .w_full()
            .when(matches!(editor.mode, Mode::Selection(_)), |el| {
                el.h_full().min_h_0()
            })
            .child(input.when(editor.mode == Mode::Filter, |el| {
                el.suffix(
                    gpui::svg()
                        .path("icons/chevDown.svg")
                        .size(gpui::px(self.ui.scene.scale.points(12.)))
                        .text_color(gpui::rgb(self.ui.scene.theme.palette().muted)),
                )
            }))
            .when(enabled, |el| {
                el.on_click(
                    cx.listener(move |this, _, window, cx| this.send(Input::Press(id), window, cx)),
                )
            })
            .into_any_element()
    }
}
