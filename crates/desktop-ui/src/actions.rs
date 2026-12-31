use crate::{shell::Workspace, widgets::*};
use gpui::{prelude::*, *};
use gpui_component::input::{Input, InputEvent, InputState};
use std::{collections::HashMap, rc::Rc};

pub struct Field {
    label: SharedString,
    value: String,
    placeholder: Option<SharedString>,
    lines: usize,
    secret: bool,
}
impl Field {
    pub fn new(label: impl Into<SharedString>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            placeholder: None,
            lines: 1,
            secret: false,
        }
    }
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }
    pub fn lines(mut self, lines: usize) -> Self {
        self.lines = lines;
        self
    }
    pub fn secret(mut self) -> Self {
        self.secret = true;
        self
    }
}

pub struct DialogSpec {
    pub title: SharedString,
    pub message: SharedString,
    pub accept: SharedString,
    pub fields: Vec<Field>,
}
impl DialogSpec {
    pub fn new(
        title: impl Into<SharedString>,
        message: impl Into<SharedString>,
        accept: impl Into<SharedString>,
    ) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
            accept: accept.into(),
            fields: Vec::new(),
        }
    }
    pub fn fields(mut self, fields: Vec<Field>) -> Self {
        self.fields = fields;
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CancelChoice {
    #[default]
    Keep,
    Stop,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CancelConfirm {
    pub prompting: bool,
    pub choice: CancelChoice,
    pub quit_after_stop: bool,
}

impl CancelConfirm {
    pub(crate) fn request(&mut self, quit: bool) -> bool {
        if self.prompting {
            self.quit_after_stop |= quit;
            return false;
        }
        self.prompting = true;
        self.choice = CancelChoice::Keep;
        self.quit_after_stop = quit;
        true
    }

    pub(crate) fn dismiss(&mut self) {
        self.prompting = false;
        self.choice = CancelChoice::Keep;
        self.quit_after_stop = false;
    }

    pub(crate) fn toggle(&mut self) {
        if self.prompting {
            self.choice = match self.choice {
                CancelChoice::Keep => CancelChoice::Stop,
                CancelChoice::Stop => CancelChoice::Keep,
            };
        }
    }

    pub(crate) fn confirm_choice(&mut self) -> Option<(CancelChoice, bool)> {
        if !self.prompting {
            return None;
        }
        let choice = self.choice;
        let quit = self.quit_after_stop;
        self.dismiss();
        Some((choice, choice == CancelChoice::Stop && quit))
    }

    pub(crate) fn sync_active(&mut self, active: bool) -> bool {
        if !active && self.prompting {
            self.dismiss();
            return true;
        }
        false
    }
}

type StopAction = Rc<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

pub(crate) struct CloseGuardSpec {
    pub title: SharedString,
    pub message: SharedString,
    pub keep_label: SharedString,
    pub stop_label: SharedString,
    pub active: Rc<dyn Fn(&Workspace) -> bool>,
    pub on_stop: StopAction,
}

struct CloseGuard {
    spec: CloseGuardSpec,
    state: CancelConfirm,
    return_focus: Option<FocusHandle>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn warning_banner(
    p: Palette,
    id: impl Into<ElementId>,
    title: SharedString,
    message: SharedString,
    keep_id: impl Into<ElementId>,
    keep_label: SharedString,
    stop_id: impl Into<ElementId>,
    stop_label: SharedString,
    selected: CancelChoice,
    on_keep: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_stop: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let amber = Hsla::from(rgb(if p.dark { 0xfbbf24 } else { 0xd97706 }));
    let heading = Hsla::from(rgb(if p.dark { 0xfde68a } else { 0x92400e }));
    let keep_btn = p
        .solid(keep_id, p.ink)
        .named(keep_label.clone())
        .px(dp(12.))
        .h(dp(32.))
        .max_w_full()
        .text_size(dp(12.5))
        .border_2()
        .border_color(if selected == CancelChoice::Keep {
            p.accent()
        } else {
            transparent_black()
        })
        .child(keep_label)
        .on_press(on_keep);
    let stop_bg = p.red.opacity(if p.dark { 0.16 } else { 0.10 });
    let stop_border = if selected == CancelChoice::Stop {
        p.red
    } else {
        p.red.opacity(if p.dark { 0.35 } else { 0.25 })
    };
    let stop_btn = p
        .control(stop_id)
        .named(stop_label.clone())
        .px(dp(12.))
        .h(dp(32.))
        .max_w_full()
        .text_size(dp(12.5))
        .bg(stop_bg)
        .text_color(p.red)
        .border_2()
        .border_color(stop_border)
        .hover(move |s| {
            s.bg(p.red.opacity(if p.dark { 0.24 } else { 0.16 }))
                .text_color(p.red)
        })
        .active(move |s| {
            s.bg(p.red.opacity(if p.dark { 0.34 } else { 0.24 }))
                .text_color(p.red)
        })
        .child(stop_label)
        .on_press(on_stop);
    let alert_text: SharedString = format!("{title} {message}").into();
    let banner = col()
        .id(id)
        .flex_shrink_0()
        .w_full()
        .p(dp(12.))
        .gap(dp(12.))
        .rounded(radius::inner(radius::DIALOG, 20.))
        .bg(amber.opacity(if p.dark { 0.16 } else { 0.12 }))
        .border_1()
        .border_color(amber.opacity(if p.dark { 0.48 } else { 0.42 }))
        .child(
            row()
                .items_start()
                .gap(dp(8.))
                .child(
                    div()
                        .mt(dp(2.))
                        .flex_shrink_0()
                        .child(icon("alert", 16., amber)),
                )
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(dp(3.))
                        .child(paragraph(title, 13.5, heading).font_weight(FontWeight::SEMIBOLD))
                        .child(paragraph(message, 12.5, p.text)),
                ),
        )
        .child(
            row()
                .w_full()
                .flex_wrap()
                .justify_end()
                .gap(dp(8.))
                .child(keep_btn)
                .child(stop_btn),
        );
    crate::access::status_text(
        div().w_full().flex_shrink_0().child(banner),
        &alert_text,
        true,
    )
}

type DialogContent = Rc<dyn Fn(&Workspace, &Context<Workspace>) -> Div>;
type Submit = Rc<dyn Fn(&mut Workspace, Vec<String>, &mut Window, &mut Context<Workspace>)>;
type SubmitGuard = Rc<dyn Fn(&Workspace, &App) -> bool>;
struct Discard {
    focus: Option<FocusHandle>,
    quit: bool,
}

#[derive(Clone, Copy)]
enum DialogSubmit {
    ConfirmButton,
    Keyboard,
}

impl DialogSubmit {
    fn allowed(self, danger: bool, discarding: bool) -> bool {
        matches!(self, Self::ConfirmButton) || !(danger || discarding)
    }
}

struct Dialog {
    title: SharedString,
    message: SharedString,
    accept: SharedString,
    dismiss: Option<SharedString>,
    danger: bool,
    width: Option<f32>,
    can_submit: bool,
    submit_when: Option<SubmitGuard>,
    fields: Vec<(SharedString, Entity<InputState>, usize, bool)>,
    submit: Submit,
    extra: Option<DialogContent>,
    show_fields: bool,
    cancel: Option<Box<dyn FnOnce()>>,
    guard: Option<(SharedString, Vec<String>)>,
    discard: Option<Discard>,
    close_guard: Option<CloseGuard>,
    return_focus: Option<FocusHandle>,
    busy: bool,
    problem: Option<SharedString>,
}
impl Drop for Dialog {
    fn drop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel();
        }
    }
}

#[derive(Default)]
pub struct Interaction {
    fields: HashMap<&'static str, Entity<InputState>>,
    dialog: Option<Dialog>,
    serial: u64,
    pub refocus: bool,
    pub restore_focus: Option<FocusHandle>,
    quit_requested: bool,
    pub(crate) copy_seq: u64,
    pub(crate) last_click_pos: Option<Point<Pixels>>,
}

impl Interaction {
    pub(crate) fn record_trigger(&mut self, pos: Point<Pixels>) {
        self.last_click_pos = Some(pos);
    }
}

impl Workspace {
    pub fn watch_input(
        &mut self,
        key: &'static str,
        hint: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(input) = self.ui.fields.get(key) {
            return input.clone();
        }
        let state = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        cx.subscribe(&state, move |s, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                if key == "search" {
                    s.settings.result_index = 0;
                }
                if key == "search" && s.page == crate::shell::Page::Marketplace {
                    s.market_search(cx);
                }
                cx.notify();
            }
        })
        .detach();
        if key == "search" {
            cx.subscribe_in(&state, window, |s, _, event: &InputEvent, w, cx| {
                if s.page == crate::shell::Page::Vocab
                    && matches!(event, InputEvent::Focus | InputEvent::Blur)
                {
                    cx.notify();
                }
                if s.page == crate::shell::Page::Settings
                    && matches!(event, InputEvent::PressEnter { .. })
                {
                    s.open_search_item(w, cx);
                }
            })
            .detach();
        }
        self.ui.fields.insert(key, state.clone());
        state
    }
    pub fn input_value(&self, key: &str, cx: &App) -> String {
        self.ui
            .fields
            .get(key)
            .map_or_else(String::new, |v| v.read(cx).value().to_string())
    }
    pub fn focus_input(&self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(state) = self.ui.fields.get(key) {
            state.update(cx, |input, cx| input.focus(window, cx));
        }
    }
    pub fn clear_and_focus_input(
        &mut self,
        key: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(state) = self.ui.fields.get(key).cloned() {
            state.update(cx, |input, cx| {
                input.set_value("", window, cx);
                input.focus(window, cx);
            });
        } else {
            self.reset_input(key);
        }
    }
    pub fn input_focused(&self, key: &str, w: &Window, cx: &App) -> bool {
        self.ui
            .fields
            .get(key)
            .is_some_and(|state| state.read(cx).focus_handle(cx).is_focused(w))
    }
    pub fn reset_input(&mut self, key: &str) {
        self.ui.fields.remove(key);
    }
    pub fn input_search(
        &mut self,
        key: &'static str,
        hint: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let hint = hint.into();
        let state = self.watch_input(key, hint.clone(), window, cx);
        let input = Input::new(&state)
            .prefix(icon("search", 14., self.p.muted))
            .cleanable(true)
            .rounded(radius::md())
            .text_size(dp(13.))
            .h(dp(crate::ui::control_height::DEFAULT));
        crate::access::input(
            div().w_full().min_w_0().child(input),
            &state,
            hint,
            false,
            false,
        )
    }
    pub fn picker(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        entries: Vec<(SharedString, bool)>,
        cx: &Context<Self>,
        choose: impl Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let id = id.into();
        let name = label.into();
        self.picker_select(id, name.clone(), name, false, None, entries, cx, choose)
    }
    pub fn picker_with_icon(
        &self,
        id: impl Into<ElementId>,
        leading_icon: &'static str,
        label: impl Into<SharedString>,
        entries: Vec<(SharedString, bool)>,
        cx: &Context<Self>,
        choose: impl Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let id = id.into();
        let name = label.into();
        self.picker_select_inner(
            id,
            name.clone(),
            name,
            Some(leading_icon),
            false,
            None,
            self.t("vocab.searchPlaceholder"),
            entries
                .into_iter()
                .map(|(title, checked)| (title, checked, None))
                .collect(),
            cx,
            choose,
        )
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn picker_select(
        &self,
        id: ElementId,
        name: SharedString,
        label: SharedString,
        fill: bool,
        bg: Option<Hsla>,
        entries: Vec<(SharedString, bool)>,
        cx: &Context<Self>,
        choose: impl Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        self.picker_select_searchable(
            id,
            name,
            label,
            fill,
            bg,
            self.t("vocab.searchPlaceholder"),
            entries
                .into_iter()
                .map(|(title, checked)| (title, checked, None))
                .collect(),
            cx,
            choose,
        )
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn picker_select_searchable(
        &self,
        id: ElementId,
        name: SharedString,
        label: SharedString,
        fill: bool,
        bg: Option<Hsla>,
        search_placeholder: SharedString,
        entries: Vec<(SharedString, bool, Option<String>)>,
        cx: &Context<Self>,
        choose: impl Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        self.picker_select_inner(
            id,
            name,
            label,
            None,
            fill,
            bg,
            search_placeholder,
            entries,
            cx,
            choose,
        )
    }
    #[allow(clippy::too_many_arguments)]
    fn picker_select_inner(
        &self,
        id: ElementId,
        name: SharedString,
        label: SharedString,
        leading_icon: Option<&'static str>,
        fill: bool,
        bg: Option<Hsla>,
        search_placeholder: SharedString,
        entries: Vec<(SharedString, bool, Option<String>)>,
        cx: &Context<Self>,
        choose: impl Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let view = cx.weak_entity();
        crate::access::Menu {
            id,
            name,
            palette: self.p,
            trigger: crate::access::MenuTrigger::Select {
                label,
                leading_icon,
                fill,
                bg,
            },
            anchor: crate::access::Menu::DEFAULT_ANCHOR,
            search_placeholder,
            empty_label: self.t("emptyStates.noOptionsAvailable"),
            empty_query_label: self.t("emptyStates.noResults.optionsQuery"),
            choices: entries
                .into_iter()
                .map(|(title, checked, search_text)| crate::access::Choice {
                    title,
                    search_text,
                    checked: Some(checked),
                    divider: false,
                    disabled: false,
                    danger: false,
                    icon: None,
                })
                .collect(),
            select: Rc::new(move |i, w, cx| {
                let _ = view.update(cx, |s, cx| choose(s, i, w, cx));
            }),
        }
        .into_any_element()
    }
    pub fn destructive(
        &mut self,
        title: impl Into<SharedString>,
        message: impl Into<SharedString>,
        accept: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
        submit: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.dialog(
            DialogSpec::new(title, message, accept),
            window,
            cx,
            move |s, _, w, cx| submit(s, w, cx),
        );
        if let Some(dialog) = &mut self.ui.dialog {
            dialog.danger = true;
        }
    }

    pub fn dialog(
        &mut self,
        spec: DialogSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
        submit: impl Fn(&mut Self, Vec<String>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let DialogSpec {
            title,
            message,
            accept,
            fields,
        } = spec;
        let return_focus = window.focused(cx);
        let mut inputs = Vec::with_capacity(fields.len());
        let protect = fields.iter().any(|f| f.lines > 1 && !f.secret);
        for f in fields {
            let placeholder = f.placeholder;
            let node = cx.new(|cx| {
                let mut input = InputState::new(window, cx)
                    .default_value(f.value)
                    .masked(f.secret);
                if let Some(hint) = placeholder {
                    input = input.placeholder(hint);
                }
                if f.lines > 1 {
                    input.multi_line(true).rows(f.lines)
                } else {
                    input
                }
            });
            if !f.secret {
                cx.subscribe(&node, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                })
                .detach();
            }
            if f.lines == 1 {
                cx.subscribe_in(&node, window, |s, input, ev: &InputEvent, w, cx| {
                    if matches!(ev, InputEvent::PressEnter { .. })
                        && s.ui.dialog.as_ref().is_some_and(|dialog| {
                            dialog.show_fields
                                && dialog.fields.iter().any(|(_, field, _, _)| field == input)
                        })
                    {
                        s.submit(DialogSubmit::Keyboard, w, cx);
                    }
                })
                .detach();
            }
            inputs.push((f.label, node, f.lines, f.secret));
        }
        if let Some((_, focus, _, _)) = inputs.first() {
            focus.update(cx, |input, cx| input.focus(window, cx));
        } else {
            window.focus(&self.focus);
        }
        self.ui.refocus = false;
        self.ui.restore_focus = None;
        self.ui.quit_requested = false;
        self.ui.serial += 1;
        self.ui.dialog = Some(Dialog {
            title,
            message,
            accept,
            dismiss: None,
            fields: inputs,
            submit: Rc::new(submit),
            guard: None,
            discard: None,
            close_guard: None,
            return_focus,
            extra: None,
            show_fields: true,
            danger: false,
            width: None,
            can_submit: true,
            submit_when: None,
            busy: false,
            cancel: None,
            problem: None,
        });
        if protect {
            self.protect_draft(self.t("desktop.discardHint"), cx);
        }
        cx.notify();
    }
    pub fn dialog_content(
        &mut self,
        render: impl Fn(&Workspace, &Context<Workspace>) -> Div + 'static,
    ) {
        if let Some(modal) = self.ui.dialog.as_mut() {
            modal.extra = Some(Rc::new(render));
        }
    }
    pub fn dialog_dismiss_label(&mut self, label: SharedString) {
        if let Some(dialog) = &mut self.ui.dialog {
            dialog.dismiss = Some(label)
        }
    }
    pub fn dialog_options(&mut self, width: f32, danger: bool, can_submit: bool) {
        if let Some(modal) = self.ui.dialog.as_mut() {
            modal.width = Some(width);
            modal.danger = danger;
            modal.can_submit = can_submit;
        }
    }
    pub fn dialog_submit_when(&mut self, check: impl Fn(&Workspace, &App) -> bool + 'static) {
        if let Some(modal) = self.ui.dialog.as_mut() {
            modal.submit_when = Some(Rc::new(check));
        }
    }
    pub fn dialog_field_value(&self, index: usize, cx: &App) -> String {
        self.ui
            .dialog
            .as_ref()
            .and_then(|d| d.fields.get(index))
            .map(|(_, state, _, _)| state.read(cx).value().to_string())
            .unwrap_or_default()
    }
    pub fn dialog_busy(&mut self, busy: bool) {
        if let Some(modal) = self.ui.dialog.as_mut() {
            modal.busy = busy;
            modal.problem = None;
        }
    }
    pub fn protect_draft(&mut self, warning: SharedString, cx: &App) {
        let values = self.form_values(cx);
        if let Some(modal) = self.ui.dialog.as_mut() {
            modal.guard = Some((warning, values));
        }
    }
    pub fn modal_id(&self) -> u64 {
        self.ui.serial
    }
    pub fn show_fields(&mut self, visible: bool) {
        if let Some(dialog) = self.ui.dialog.as_mut() {
            dialog.show_fields = visible;
            dialog.problem = None;
        }
    }
    pub fn form_focus(&self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, state, _, _)) = self.ui.dialog.as_ref().and_then(|d| d.fields.get(index)) {
            state.update(cx, |v, cx| v.focus(w, cx));
        }
    }
    pub fn form_text(&self, index: usize, cx: &App) -> String {
        self.ui
            .dialog
            .as_ref()
            .and_then(|m| m.fields.get(index))
            .map(|(_, state, _, _)| state.read(cx).value().to_string())
            .unwrap_or_default()
    }
    pub fn on_cancel(&mut self, cancel: impl FnOnce() + 'static) {
        if let Some(dialog) = self.ui.dialog.as_mut() {
            dialog.cancel = Some(Box::new(cancel));
        }
    }
    pub(crate) fn dialog_close_guard(&mut self, spec: CloseGuardSpec) {
        if let Some(dialog) = self.ui.dialog.as_mut() {
            dialog.close_guard = Some(CloseGuard {
                spec,
                state: CancelConfirm::default(),
                return_focus: None,
            });
        }
    }
    fn close_guard_active(&self) -> bool {
        self.ui
            .dialog
            .as_ref()
            .and_then(|d| d.close_guard.as_ref())
            .is_some_and(|g| (g.spec.active)(self))
    }
    pub(crate) fn sync_close_guard(&mut self, cx: &mut Context<Self>) {
        let active = self.close_guard_active();
        if let Some(guard) = self.ui.dialog.as_mut().and_then(|d| d.close_guard.as_mut())
            && guard.state.sync_active(active)
        {
            guard.return_focus = None;
            cx.notify();
        }
    }
    pub fn confirmed(&mut self, cx: &mut Context<Self>) {
        if let Some(mut dialog) = self.ui.dialog.take() {
            dialog.cancel = None;
            self.ui.restore_focus = dialog.return_focus.take();
            if self.style_editor_open() {
                self.ui.change_surface();
            }
            self.ui.refocus = true;
        }
        self.after_dialog_closed(cx);
        cx.notify();
    }
    fn draft_changed(&self, cx: &App) -> bool {
        self.ui.dialog.as_ref().is_some_and(|dialog| {
            dialog.guard.as_ref().is_some_and(|(_, initial)| {
                dialog
                    .fields
                    .iter()
                    .zip(initial)
                    .any(|((_, field, _, _), text)| {
                        field.read(cx).value().as_ref() != text.as_str()
                    })
            })
        })
    }

    pub(crate) fn guard_dialog_quit(&mut self, cx: &mut Context<Self>) -> bool {
        if self
            .ui
            .dialog
            .as_ref()
            .is_some_and(|d| d.busy || d.discard.is_some())
        {
            return true;
        }
        let guard_active = self.close_guard_active();
        if guard_active || self.draft_changed(cx) {
            self.ui.quit_requested = true;
            cx.notify();
            return true;
        }
        false
    }

    pub(crate) fn check_dialog_quit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.ui.quit_requested) {
            if self.close_guard_active() {
                self.request_close_guard(true, w, cx);
            } else {
                self.ask_discard(true, w, cx);
            }
        }
    }

    fn request_close_guard(&mut self, quit: bool, window: &mut Window, cx: &mut Context<Self>) {
        let focused = window.focused(cx);
        if let Some(guard) = self.ui.dialog.as_mut().and_then(|d| d.close_guard.as_mut()) {
            if guard.state.request(quit) {
                guard.return_focus = focused;
                window.focus(&self.focus);
            }
            cx.notify();
        }
    }

    fn dismiss_close_guard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let restore = self
            .ui
            .dialog
            .as_mut()
            .and_then(|d| d.close_guard.as_mut())
            .and_then(|g| {
                g.state.dismiss();
                g.return_focus.take()
            });
        window.focus(restore.as_ref().unwrap_or(&self.focus));
        cx.notify();
    }

    fn confirm_close_guard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.close_guard_active() {
            self.sync_close_guard(cx);
            return;
        }
        let quit = self
            .ui
            .dialog
            .as_mut()
            .and_then(|d| d.close_guard.as_mut())
            .map(|g| {
                let quit = g.state.quit_after_stop;
                g.state.dismiss();
                quit
            })
            .unwrap_or(false);
        self.stop_close_guard(quit, window, cx);
    }

    fn activate_close_guard_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.close_guard_active();
        let outcome = self
            .ui
            .dialog
            .as_mut()
            .and_then(|d| d.close_guard.as_mut())
            .and_then(|g| {
                if g.state.sync_active(active) {
                    g.return_focus = None;
                    None
                } else {
                    g.state.confirm_choice()
                }
            });
        match outcome {
            Some((CancelChoice::Keep, _)) => self.dismiss_close_guard(window, cx),
            Some((CancelChoice::Stop, quit)) => self.stop_close_guard(quit, window, cx),
            None => {
                if !active {
                    cx.notify();
                }
            }
        }
    }

    fn stop_close_guard(&mut self, quit: bool, window: &mut Window, cx: &mut Context<Self>) {
        let on_stop = self
            .ui
            .dialog
            .as_ref()
            .and_then(|d| d.close_guard.as_ref())
            .map(|g| g.spec.on_stop.clone());
        if let Some(on_stop) = on_stop {
            on_stop(self, window, cx);
        }
        if quit && !self.has_dialog() {
            self.request_quit(cx);
        }
    }

    fn ask_discard(&mut self, quit: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.ui.dialog {
            dialog.discard = Some(Discard {
                focus: window.focused(cx),
                quit,
            });
            window.focus(&self.focus);
            cx.notify();
        }
    }

    pub fn cancel_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ui.dialog.is_none() && self.style_editor_open() {
            return self.close_style_editor(false, window, cx);
        }
        if self.ui.dialog.as_ref().is_some_and(|modal| modal.busy) {
            return;
        }
        let guard_active = self.close_guard_active();
        if let Some(guard) = self.ui.dialog.as_mut().and_then(|d| d.close_guard.as_mut())
            && guard.state.sync_active(guard_active)
        {
            guard.return_focus = None;
        }
        if guard_active {
            self.request_close_guard(false, window, cx);
            return;
        }
        if let Some(discard) = self.ui.dialog.as_mut().and_then(|d| d.discard.take()) {
            window.focus(discard.focus.as_ref().unwrap_or(&self.focus));
            cx.notify();
            return;
        }
        if self.draft_changed(cx) {
            self.ask_discard(false, window, cx);
            return;
        }
        self.dismiss_dialog(window, cx);
    }

    fn dismiss_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let previous = self
            .ui
            .dialog
            .take()
            .and_then(|mut dialog| dialog.return_focus.take());
        if self.style_editor_open() {
            self.ui.change_surface();
        }
        window.focus(previous.as_ref().unwrap_or(&self.focus));
        self.after_dialog_closed(cx);
        cx.notify();
    }

    pub fn problem(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.ui.dialog {
            dialog.problem = Some(text.into());
            dialog.busy = false;
            cx.notify();
        } else {
            self.toast(text, true, cx);
        }
    }
    pub fn work<T: Send + 'static>(
        &self,
        cx: &mut Context<Self>,
        task: impl Future<Output = anyhow::Result<T>> + Send + 'static,
        finish: impl FnOnce(&mut Self, anyhow::Result<T>, &mut Context<Self>) + 'static,
    ) {
        let handle = tokio::spawn(task);
        cx.spawn(async move |view, cx| {
            let result = handle.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = view.update(cx, |s, cx| {
                finish(s, result, cx);
                cx.notify();
            });
        })
        .detach();
    }
    pub fn save_dialog<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        task: impl Future<Output = anyhow::Result<T>> + Send + 'static,
        finish: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        if let Some(dialog) = &mut self.ui.dialog {
            if dialog.busy {
                return;
            }
            dialog.busy = true;
            dialog.problem = None;
            cx.notify();
        }
        let serial = self.ui.serial;
        self.work(cx, task, move |s, result, cx| match result {
            Ok(value) => {
                if s.ui.serial == serial {
                    s.confirmed(cx);
                }
                finish(s, value, cx);
            }
            Err(error) if s.ui.serial == serial => s.problem(error.to_string(), cx),
            Err(error) => s.toast(error.to_string(), true, cx),
        });
    }
    fn submit(&mut self, origin: DialogSubmit, w: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.ui.dialog.as_ref().filter(|d| !d.busy) else {
            return;
        };
        if !origin.allowed(dialog.danger, dialog.discard.is_some()) {
            return;
        }
        if let Some(discard) = &dialog.discard {
            let quit = discard.quit;
            self.dismiss_dialog(w, cx);
            if quit {
                self.request_quit(cx);
            }
            return;
        }
        if dialog
            .close_guard
            .as_ref()
            .is_some_and(|g| g.state.prompting && (g.spec.active)(self))
        {
            return;
        }
        let can_submit = dialog.can_submit
            && dialog
                .submit_when
                .as_ref()
                .is_none_or(|check| check(self, cx));
        if !can_submit {
            return;
        }
        let values = dialog
            .fields
            .iter()
            .map(|(_, state, _, _)| state.read(cx).value().to_string())
            .collect();
        let submit = dialog.submit.clone();
        submit(self, values, w, cx);
    }
    pub fn has_dialog(&self) -> bool {
        self.ui.dialog_visible() || self.style_editor_open()
    }
    pub fn dialog_layer(&self, w: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let layer = &self.motion.dialog;
        let Some(dialog) = self.ui.dialog.as_ref() else {
            return layer.fade_out(w);
        };
        let p = self.p;
        let discarding = dialog.discard.is_some();
        let title = if discarding {
            self.t("desktop.discard")
        } else {
            dialog.title.clone()
        };
        let message = if discarding {
            dialog
                .guard
                .as_ref()
                .map(|(message, _)| message.clone())
                .unwrap_or_default()
        } else {
            dialog.message.clone()
        };
        let has_fields = !dialog.fields.is_empty();
        let fields_block = (dialog.show_fields && !discarding && has_fields).then(|| {
            col()
                .gap(dp(16.))
                .children(dialog.fields.iter().enumerate().map(
                    |(i, (title, state, lines, secret))| {
                        col()
                            .gap(dp(4.))
                            .flex_shrink_0()
                            .child(
                                label(title.clone(), 13., p.text).font_weight(FontWeight::MEDIUM),
                            )
                            .child(crate::access::input(
                                div().w_full().child(
                                    Input::new(state)
                                        .tab_index(i as isize)
                                        .disabled(dialog.busy)
                                        .h(dp(36. + (*lines - 1) as f32 * 21.))
                                        .rounded(radius::inner(radius::DIALOG, 20.))
                                        .when(*secret, |input| input.mask_toggle()),
                                ),
                                state,
                                title.clone(),
                                *secret,
                                dialog.busy,
                            ))
                    },
                ))
        });
        let has_extra = dialog.extra.is_some() && !discarding;
        let body = col()
            .when(!message.is_empty(), |d| {
                d.child(
                    div()
                        .when(has_fields || has_extra, |d| d.pb(dp(16.)))
                        .child(paragraph(message, 14., p.secondary)),
                )
            })
            .when(has_fields, |d| {
                d.child(crate::motion::Disclosure {
                    id: ("dialog-fields", self.modal_id()).into(),
                    body: fields_block.map(|b| b.when(has_extra, |d| d.pb(dp(16.)))),
                })
            })
            .children(
                dialog
                    .extra
                    .as_ref()
                    .filter(|_| !discarding)
                    .map(|f| f(self, cx)),
            );
        let settled_action = if discarding {
            self.t("desktop.discard")
        } else {
            dialog.accept.clone()
        };
        let action_name = if dialog.busy && !discarding {
            self.t("common.loading")
        } else {
            settled_action.clone()
        };
        let accept_bg = if dialog.danger || discarding {
            p.red
        } else {
            p.ink
        };
        let accept_fg = if accept_bg == p.ink { p.bg } else { white() };
        let problem_slot = dialog
            .problem
            .clone()
            .filter(|_| !discarding)
            .map(|error| paragraph(error, 13., p.red).w_full().flex_shrink_0());
        let show_close_guard = !discarding
            && dialog
                .close_guard
                .as_ref()
                .is_some_and(|g| g.state.prompting && (g.spec.active)(self));
        let base_width =
            dialog
                .width
                .unwrap_or(if dialog.fields.iter().any(|(_, _, n, _)| *n > 1) {
                    580.
                } else {
                    440.
                });
        let close_guard_slot = crate::motion::Disclosure {
            id: ("dialog-close-guard", self.modal_id()).into(),
            body: dialog
                .close_guard
                .as_ref()
                .filter(|_| show_close_guard)
                .map(|guard| {
                    div().w_full().pt(dp(12.)).child(warning_banner(
                        p,
                        ("dialog-close-guard-banner", self.modal_id()),
                        guard.spec.title.clone(),
                        guard.spec.message.clone(),
                        "dialog-guard-keep",
                        guard.spec.keep_label.clone(),
                        "dialog-guard-stop",
                        guard.spec.stop_label.clone(),
                        guard.state.choice,
                        self.click(cx, |s, w, cx| s.dismiss_close_guard(w, cx)),
                        self.click(cx, |s, w, cx| s.confirm_close_guard(w, cx)),
                    ))
                }),
        };
        let can_submit = dialog.can_submit
            && dialog
                .submit_when
                .as_ref()
                .is_none_or(|check| check(self, cx));
        let panel = col()
            .id("dialog-panel")
            .occlude()
            .rounded(radius::dialog())
            .shadow(p.popup_shadow())
            .p(dp(20.))
            .bg(p.bg)
            .w(dp(base_width))
            .max_w(relative(0.94))
            .max_h(relative(0.91))
            .gap(dp(16.))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                col()
                    .w_full()
                    .flex_shrink_0()
                    .child(
                        row()
                            .justify_between()
                            .gap(dp(12.))
                            .child(
                                paragraph(title, 19., p.ink)
                                    .w_auto()
                                    .flex_1()
                                    .min_w_0()
                                    .text_wrap_balance()
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(p.tool("dismiss", "x", self.t("common.close")).when_else(
                                dialog.busy || show_close_guard,
                                |d| d.opacity(0.42).cursor_default(),
                                |d| d.on_press(self.click(cx, |s, w, cx| s.cancel_dialog(w, cx))),
                            )),
                    )
                    .child(close_guard_slot),
            )
            .child(crate::ui::OverlayScroll::new("dialog-body", p, body).fit_content())
            .child(
                col()
                    .gap(dp(12.))
                    .flex_shrink_0()
                    .children(problem_slot)
                    .child(
                        row()
                            .flex_wrap()
                            .gap(dp(8.))
                            .justify_end()
                            .flex_shrink_0()
                            .child(
                                p.button(
                                    "cancel",
                                    dialog
                                        .dismiss
                                        .clone()
                                        .filter(|_| !discarding)
                                        .unwrap_or_else(|| self.t("common.cancel")),
                                )
                                .when_else(
                                    dialog.busy || show_close_guard,
                                    |d| d.opacity(0.45).cursor_default(),
                                    |d| {
                                        d.on_press(
                                            self.click(cx, |s, w, cx| s.cancel_dialog(w, cx)),
                                        )
                                    },
                                ),
                            )
                            .child(
                                p.morph(
                                    ("accept", self.modal_id()),
                                    p.solid("accept", accept_bg).named(action_name).when_else(
                                        dialog.busy
                                            || show_close_guard
                                            || (!discarding && !can_submit),
                                        |d| d.opacity(0.48).cursor_default(),
                                        |d| {
                                            d.on_press(self.click(cx, |s, w, cx| {
                                                s.submit(DialogSubmit::ConfirmButton, w, cx)
                                            }))
                                        },
                                    ),
                                    settled_action,
                                    accept_fg,
                                )
                                .pad_x(14.)
                                .busy(dialog.busy && !discarding),
                            ),
                    ),
            );
        Some(
            row()
                .id("backdrop")
                .map(crate::access::modal)
                .absolute()
                .inset_0()
                .size_full()
                .occlude()
                .justify_center()
                .on_click(self.click(cx, |s, w, cx| s.cancel_dialog(w, cx)))
                .child(layer.scrim(black().opacity(if p.dark { 0.46 } else { 0.25 }), w))
                .child(layer.panel.show(
                    (self.modal_id(), discarding),
                    crate::motion::Effect::Dialog,
                    panel,
                    w,
                ))
                .into_any_element(),
        )
    }
    pub(crate) fn tab_form_field(&self, backwards: bool, w: &mut Window, cx: &mut Context<Self>) {
        let fields: Vec<_> = if let Some(d) = &self.ui.dialog {
            if !d.show_fields || d.busy || d.discard.is_some() {
                return;
            }
            d.fields.iter().map(|(_, v, _, _)| v).collect()
        } else {
            self.style_fields().collect()
        };
        let n = fields.len();
        if n == 0 {
            return;
        }
        let current = fields
            .iter()
            .position(|v| v.read(cx).focus_handle(cx).is_focused(w));
        let index = if backwards {
            (current.unwrap_or(0) + n - 1) % n
        } else {
            current.map_or(0, |i| (i + 1) % n)
        };
        fields[index].update(cx, |v, cx| v.focus(w, cx));
        cx.stop_propagation();
    }

    pub fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if crate::ui::popconfirm_focused(window, cx) {
            return;
        }
        let cmd = if cfg!(target_os = "macos") {
            e.keystroke.modifiers.platform
        } else {
            e.keystroke.modifiers.control
        };
        let key = e.keystroke.key.as_str();
        if cmd
            && e.keystroke.modifiers.shift
            && !e.keystroke.modifiers.alt
            && key.eq_ignore_ascii_case("m")
            && !e.is_held
        {
            self.toggle_motion_tuning(cx);
            cx.stop_propagation();
            return;
        }
        if cmd
            && e.keystroke.modifiers.shift
            && !e.keystroke.modifiers.alt
            && key.eq_ignore_ascii_case("g")
            && !e.is_held
        {
            self.toggle_gallery(cx);
            cx.stop_propagation();
            return;
        }
        if self.gallery.open && key == "escape" {
            self.gallery.open = false;
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if crate::access::menu_key(key, window, cx) {
            return;
        }
        if crate::hover::handle_key(key, window, cx) {
            cx.stop_propagation();
            return;
        }
        if key == "escape" && self.close_notification_inbox(cx) {
            cx.stop_propagation();
            return;
        }
        if self.has_preview(cx) && key == "escape" {
            self.close_preview(cx);
            cx.stop_propagation();
            return;
        }
        if self.has_dialog() {
            let close_guard_active = self.close_guard_active();
            let mut cleared_guard_focus = None;
            let close_guard_prompting =
                if let Some(guard) = self.ui.dialog.as_mut().and_then(|d| d.close_guard.as_mut()) {
                    if guard.state.sync_active(close_guard_active) {
                        cleared_guard_focus = guard.return_focus.take();
                    }
                    guard.state.prompting && close_guard_active
                } else {
                    false
                };
            if let Some(restore) = cleared_guard_focus {
                window.focus(&restore);
                cx.notify();
            }
            if close_guard_prompting {
                if key == "escape" {
                    // Only an explicit choice can dismiss this question.
                    cx.stop_propagation();
                } else if matches!(key, "tab" | "left" | "right")
                    && !cmd
                    && !e.keystroke.modifiers.alt
                {
                    if let Some(guard) =
                        self.ui.dialog.as_mut().and_then(|d| d.close_guard.as_mut())
                    {
                        guard.state.toggle();
                        cx.notify();
                    }
                    cx.stop_propagation();
                } else if matches!(key, "enter" | "space" | " ")
                    && !e.is_held
                    && !cmd
                    && !e.keystroke.modifiers.alt
                    && !e.keystroke.modifiers.control
                {
                    self.activate_close_guard_choice(window, cx);
                    cx.stop_propagation();
                }
                return;
            }
            if key == "escape" {
                self.cancel_dialog(window, cx);
                cx.stop_propagation();
            } else if key == "tab" && !cmd && !e.keystroke.modifiers.alt {
                self.tab_form_field(e.keystroke.modifiers.shift, window, cx);
            } else if cmd && matches!(key, "s" | "enter") && !self.ui.dialog_visible() {
                self.save_style(false, window, cx);
                cx.stop_propagation();
            } else if key == "enter"
                && !e.is_held
                && (cmd
                    || self.ui.dialog.as_ref().is_some_and(|d| {
                        d.discard.is_none()
                            && !d.danger
                            && d.fields.is_empty()
                            && !e.keystroke.modifiers.modified()
                    }))
            {
                self.submit(DialogSubmit::Keyboard, window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if self.setup_open() {
            if key == "escape" {
                self.close_setup(cx);
                cx.stop_propagation();
            } else if cmd && key == "n" && self.add_service_channel(cx) {
                cx.stop_propagation();
            }
            return;
        }
        if !e.keystroke.modifiers.modified() && self.history_key(key, e.is_held, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.guide_key(key, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.guide_open() {
            return;
        }
        if key == "escape"
            && self.page == crate::shell::Page::Vocab
            && self.vocab_escape(window, cx)
        {
            cx.stop_propagation();
            return;
        }
        if self.page == crate::shell::Page::Settings && self.settings_key(key, cmd, window, cx) {
            cx.stop_propagation();
            return;
        }
        if key == "escape" && self.page == crate::shell::Page::Settings {
            self.settings_back(window, cx);
            cx.stop_propagation();
            return;
        }
        if cmd && !e.keystroke.modifiers.shift && !e.keystroke.modifiers.alt {
            use crate::shell::Page::*;
            let pages = [
                Overview,
                History,
                Vocab,
                Styles,
                Marketplace,
                Rules,
                Corrections,
                Translation,
                QuickNote,
            ];
            if let Some(i) = key
                .parse::<usize>()
                .ok()
                .filter(|i| (1..=pages.len()).contains(i))
            {
                window.focus(&self.focus);
                self.activate_page(pages[i - 1], cx);
                cx.stop_propagation();
                return;
            }
            if key == "u" {
                self.go(Usage, cx);
                cx.stop_propagation();
                return;
            }
            if key == "n" && self.page == Vocab {
                self.add_word(window, cx);
                cx.stop_propagation();
                return;
            }
            if key == "n" && self.page == Styles {
                self.edit_style(None, window, cx);
                cx.stop_propagation();
                return;
            }
        }
        if key == "escape" && self.handle_overlay_escape(window, cx) {
            cx.stop_propagation();
            return;
        }
        if cmd && matches!(key, "k" | "f") {
            if matches!(
                self.page,
                crate::shell::Page::History | crate::shell::Page::QuickNote
            ) {
                self.show_history_list();
            }
            self.focus_input(search_key_for_page(self.page), window, cx);
            cx.notify();
            cx.stop_propagation();
        }
    }
}
impl Workspace {
    pub fn copy(&mut self, text: String, cx: &mut Context<Self>) {
        self.copy_with_success(text, cx, |_, _, _| {});
    }

    pub(crate) fn is_copied(&self, key: &str) -> bool {
        self.copied.as_deref() == Some(key)
    }

    pub(crate) fn copy_for(
        &mut self,
        key: impl Into<String>,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let key = key.into();
        self.copy_with_success(text, cx, move |s, seq, cx| {
            s.ui.copy_seq = seq;
            s.copied = Some(key.clone());
            cx.spawn(async move |this, cx| {
                Timer::after(std::time::Duration::from_millis(1500)).await;
                let _ = this.update(cx, |s, cx| {
                    if should_clear_copied(s.ui.copy_seq, seq, s.copied.as_deref(), &key) {
                        s.copied = None;
                        cx.notify();
                    }
                });
            })
            .detach();
        });
    }
}

fn should_clear_copied(
    current_seq: u64,
    timer_seq: u64,
    current_key: Option<&str>,
    key: &str,
) -> bool {
    current_seq == timer_seq && current_key == Some(key)
}
pub(crate) fn search_key_for_page(page: crate::shell::Page) -> &'static str {
    use crate::shell::Page;
    match page {
        Page::History => "history-search",
        Page::QuickNote => "quick-note-search",
        Page::Vocab => "vocab-search",
        _ => "search",
    }
}

impl Interaction {
    pub fn change_surface(&mut self) {
        self.serial += 1;
    }
    pub fn dialog_visible(&self) -> bool {
        self.dialog.is_some()
    }
    pub fn clear_search(&mut self) {
        self.fields.remove("vocab-search");
    }
    pub fn clear_all_searches(&mut self) {
        for key in [
            "search",
            "history-search",
            "quick-note-search",
            "vocab-search",
        ] {
            self.fields.remove(key);
        }
    }
}
impl Workspace {
    pub fn form_values(&self, cx: &App) -> Vec<String> {
        self.ui
            .dialog
            .as_ref()
            .map(|m| {
                m.fields
                    .iter()
                    .map(|(_, v, _, _)| v.read(cx).value().to_string())
                    .collect()
            })
            .unwrap_or_default()
    }
    pub fn choose_file(
        &self,
        prompt: SharedString,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, std::path::PathBuf, &mut Context<Self>) + 'static,
    ) {
        let request = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt),
        });
        cx.spawn(async move |view, cx| match request.await {
            Ok(Ok(Some(mut files))) if !files.is_empty() => {
                let _ = view.update(cx, |s, cx| action(s, files.remove(0), cx));
            }
            Ok(Err(error)) => {
                let _ = view.update(cx, |s, cx| s.problem(error.to_string(), cx));
            }
            _ => {}
        })
        .detach();
    }
    pub fn save_to(
        &self,
        filename: String,
        cx: &mut Context<Self>,
        action: impl FnOnce(std::path::PathBuf) -> anyhow::Result<()> + Send + 'static,
    ) {
        let request =
            cx.prompt_for_new_path(self.desktop.core.export_start_directory(), Some(&filename));
        cx.spawn(async move |view, cx| {
            let path = match request.await {
                Ok(Ok(Some(path))) => path,
                Ok(Err(error)) => {
                    let _ = view.update(cx, |s, cx| s.toast(error.to_string(), true, cx));
                    return;
                }
                _ => return,
            };
            let display = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_owned)
                .unwrap_or_else(|| filename.clone());
            let progress_id = view
                .update(cx, |s, cx| {
                    let msg = s
                        .lang
                        .fmt("desktop.exporting", &[("name", display.clone())]);
                    s.start_progress_toast(msg, cx)
                })
                .unwrap_or(0);
            let target = path.clone();
            let result = tokio::task::spawn_blocking(move || action(target))
                .await
                .map_err(anyhow::Error::from)
                .and_then(|r| r);
            let _ = view.update(cx, |s, cx| match result {
                Ok(()) => {
                    let msg = s.lang.fmt("desktop.exported", &[("name", display.clone())]);
                    let reveal_path = path.clone();
                    let reveal = crate::toast::ToastAction {
                        label: s.t("desktop.revealInFiles"),
                        callback: std::rc::Rc::new(move |s, _, cx| {
                            if let Err(error) = s.desktop.core.request_host_action(
                                openless_core::HostAction::RevealPath(reveal_path.clone()),
                            ) {
                                s.toast(error.to_string(), true, cx);
                            }
                        }),
                    };
                    if !s.finish_progress_toast(
                        progress_id,
                        msg.clone(),
                        crate::toast::ToastTone::Done,
                        Some(reveal.clone()),
                        cx,
                    ) {
                        let spec = crate::notifications::NotificationSpec::new(
                            msg,
                            path.display().to_string(),
                            crate::notifications::NotifKind::Success,
                        )
                        .action(
                            crate::notifications::NotifAction::primary(
                                reveal.label,
                                reveal.callback,
                            ),
                        );
                        s.notify(spec, cx);
                    }
                }
                Err(e) => {
                    let err_text = e.to_string();
                    if !s.finish_progress_toast(
                        progress_id,
                        err_text.clone(),
                        crate::toast::ToastTone::Error,
                        None,
                        cx,
                    ) {
                        let spec = crate::notifications::NotificationSpec::new(
                            s.t("common.operationFailed"),
                            err_text,
                            crate::notifications::NotifKind::Error,
                        );
                        s.notify(spec, cx);
                    }
                }
            });
        })
        .detach();
    }
}

pub(crate) struct MenuEntry<A> {
    action: A,
    title: SharedString,
    glyph: &'static str,
    disabled: bool,
    divider: bool,
    danger: bool,
}
impl<A> MenuEntry<A> {
    pub fn new(action: A, glyph: &'static str, title: SharedString) -> Self {
        Self {
            action,
            glyph,
            title,
            disabled: false,
            divider: false,
            danger: false,
        }
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn divider(mut self, divider: bool) -> Self {
        self.divider = divider;
        self
    }
    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }
}

impl Workspace {
    pub(crate) fn action_menu<A: Copy + 'static>(
        &self,
        id: &'static str,
        hint: SharedString,
        entries: Vec<MenuEntry<A>>,
        cx: &Context<Self>,
        select: impl Fn(&mut Self, A, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let p = self.p;
        let tip_hint = hint.clone();
        self.custom_action_menu(
            id.into(),
            hint,
            entries,
            cx,
            move |open| {
                p.control(id)
                    .size(dp(34.))
                    .rounded_full()
                    .when(open, |d| d.bg(p.hover))
                    .child(icon("more", 16., p.secondary))
                    .hover_label(tip_hint)
            },
            select,
        )
    }
    pub(crate) fn custom_action_menu<A: Copy + 'static>(
        &self,
        id: ElementId,
        hint: SharedString,
        entries: Vec<MenuEntry<A>>,
        cx: &Context<Self>,
        trigger: impl FnOnce(bool) -> Stateful<Div> + 'static,
        select: impl Fn(&mut Self, A, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let view = cx.weak_entity();
        let (actions, choices): (Vec<_>, Vec<_>) = entries
            .into_iter()
            .map(|entry| {
                (
                    entry.action,
                    crate::access::Choice {
                        title: entry.title,
                        search_text: None,
                        icon: Some(entry.glyph),
                        disabled: entry.disabled,
                        divider: entry.divider,
                        danger: entry.danger,
                        checked: None,
                    },
                )
            })
            .unzip();
        crate::access::Menu {
            id,
            name: hint,
            palette: self.p,
            trigger: crate::access::MenuTrigger::Custom(Box::new(trigger)),
            anchor: crate::access::Menu::DEFAULT_ANCHOR,
            search_placeholder: self.t("vocab.searchPlaceholder"),
            empty_label: self.t("emptyStates.noOptionsAvailable"),
            empty_query_label: self.t("emptyStates.noResults.optionsQuery"),
            choices,
            select: Rc::new(move |i, w, cx| {
                if let Some(&action) = actions.get(i) {
                    let _ = view.update(cx, |s, cx| select(s, action, w, cx));
                }
            }),
        }
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{CancelChoice, CancelConfirm, DialogSubmit, should_clear_copied};

    #[test]
    fn enter_and_shortcuts_cannot_accept_destructive_or_discard_dialogs() {
        for (danger, discarding) in [(true, true), (true, false), (false, true)] {
            assert!(!DialogSubmit::Keyboard.allowed(danger, discarding));
            assert!(DialogSubmit::ConfirmButton.allowed(danger, discarding));
        }
        assert!(DialogSubmit::Keyboard.allowed(false, false));
    }

    #[test]
    fn copy_clear_guard_prevents_stale_timer_from_clearing_newer_or_other_key() {
        assert!(should_clear_copied(
            3,
            3,
            Some("oauth-code:7"),
            "oauth-code:7"
        ));
        assert!(!should_clear_copied(
            4,
            3,
            Some("oauth-code:7"),
            "oauth-code:7"
        ));
        assert!(!should_clear_copied(
            3,
            3,
            Some("other-record"),
            "oauth-code:7"
        ));
        assert!(!should_clear_copied(3, 3, None, "oauth-code:7"));
    }

    #[test]
    fn cancel_confirm_defaults_to_keep_and_ignores_repeated_accidental_requests() {
        let mut guard = CancelConfirm::default();
        assert!(!guard.prompting);
        assert_eq!(guard.choice, CancelChoice::Keep);
        assert_eq!(guard.confirm_choice(), None);

        // First accidental backdrop/Esc/close opens inline prompt with safe default (Keep).
        assert!(guard.request(false));
        assert!(guard.prompting);
        assert_eq!(guard.choice, CancelChoice::Keep);
        assert!(!guard.quit_after_stop);

        // Repeated click while warning is open must not flip choice or cancel.
        assert!(!guard.request(false));
        assert!(guard.prompting);
        assert_eq!(guard.choice, CancelChoice::Keep);

        // Even after moving focus to Stop, repeated outside/close request must not dismiss or flip.
        guard.toggle();
        assert_eq!(guard.choice, CancelChoice::Stop);
        assert!(!guard.request(false));
        assert!(guard.prompting);
        assert_eq!(guard.choice, CancelChoice::Stop);
        guard.toggle();
        assert_eq!(guard.choice, CancelChoice::Keep);

        // Quit request while already prompting preserves quit flag without cancelling.
        assert!(!guard.request(true));
        assert!(guard.prompting);
        assert!(guard.quit_after_stop);
        assert_eq!(guard.choice, CancelChoice::Keep);

        // Confirming Keep clears quit_after_stop and returns Keep without stopping.
        assert_eq!(guard.confirm_choice(), Some((CancelChoice::Keep, false)));
        assert!(!guard.prompting);
        assert!(!guard.quit_after_stop);
    }

    #[test]
    fn cancel_confirm_keyboard_toggle_stop_and_inactive_sync() {
        let mut guard = CancelConfirm::default();
        assert!(guard.request(true));
        guard.toggle();
        assert_eq!(guard.choice, CancelChoice::Stop);

        // Toggling back to Keep stays safe.
        guard.toggle();
        assert_eq!(guard.choice, CancelChoice::Keep);

        // Explicitly moving to Stop and confirming reports Stop + quit flag.
        guard.toggle();
        assert_eq!(guard.confirm_choice(), Some((CancelChoice::Stop, true)));
        assert!(!guard.prompting);
        assert_eq!(guard.choice, CancelChoice::Keep);

        // Dismiss (Esc on warning) always clears state safely.
        assert!(guard.request(true));
        guard.toggle();
        guard.dismiss();
        assert!(!guard.prompting);
        assert!(!guard.quit_after_stop);
        assert_eq!(guard.choice, CancelChoice::Keep);

        // If flow finishes/expires/errors while warning is visible, sync_active hides it.
        assert!(guard.request(false));
        assert!(!guard.sync_active(true));
        assert!(guard.prompting);
        assert!(guard.sync_active(false));
        assert!(!guard.prompting);
        assert!(!guard.sync_active(false));
    }
}
