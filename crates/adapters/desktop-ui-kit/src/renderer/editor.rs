use super::{
    gpui::{Context, Entity, EntityInputHandler, Focusable, Subscription, Window},
    gpui_component::input::{Input as NativeInput, InputEvent, InputState},
    *,
};

pub(super) struct Editor {
    state: Entity<InputState>,
    _events: Subscription,
    external: String,
    observed: String,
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
        fn editors<'a>(items: &'a [Control], out: &mut Vec<&'a Control>) {
            for control in items {
                if control.kind.editable() {
                    out.push(control);
                }
                if let Kind::Section {
                    expanded: true,
                    children,
                } = &control.kind
                {
                    editors(children, out);
                }
            }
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
            let (value, hint) = match &field.kind {
                Kind::TextInput { value, placeholder } => (value.as_str(), placeholder.as_str()),
                Kind::Dropdown { choices, selected } => (
                    self.ui
                        .search(id)
                        .map(|s| s.0)
                        .or_else(|| selected.and_then(|i| choices.get(i).map(String::as_str)))
                        .unwrap_or(""),
                    field.label.as_str(),
                ),
                _ => continue,
            };
            let editor = self.editors.entry(id).or_insert_with(|| {
                let state = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(hint.to_owned())
                        .default_value(value.to_owned())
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
                        InputEvent::PressEnter { .. } => {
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
                    observed: value.to_owned(),
                    state,
                    _events: events,
                    external: value.to_owned(),
                }
            });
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
        if !self.overlay {
            if let Some(editor) = self.ui.focused().and_then(|id| self.editors.get(&id)) {
                window.focus(&editor.state.focus_handle(cx));
            } else {
                window.focus(&self.focus);
            }
        }
    }
    pub(super) fn field(&self, id: Id, enabled: bool, cx: &mut Context<Self>) -> gpui::AnyElement {
        let state = &self.editors[&id].state;
        div()
            .id(("editor", id))
            .w_full()
            .child(NativeInput::new(state).disabled(!enabled))
            .when(enabled, |el| {
                el.on_click(
                    cx.listener(move |this, _, window, cx| this.send(Input::Press(id), window, cx)),
                )
            })
            .into_any_element()
    }
}
