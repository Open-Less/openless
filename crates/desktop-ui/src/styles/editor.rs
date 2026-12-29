mod view;

use super::*;
use crate::shell::Page;
use gpui_component::input::{InputEvent, InputState};
use openless_core::{StylePackExample, StylePackRuntimeDiagnostics};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Eq, PartialEq)]
enum Property {
    Name,
    Author,
    Version,
    Tags,
    Description,
    Model,
    Compatibility,
    Dictation,
    Selection,
    Voice,
}

impl Property {
    fn field(self) -> &'static str {
        use Property::*;
        match self {
            Name => "style.pack.fieldName",
            Author => "style.pack.fieldAuthor",
            Version => "style.pack.fieldVersion",
            Tags => "style.pack.fieldTags",
            Description => "style.pack.fieldDescription",
            Model => "style.pack.fieldModel",
            Compatibility => "style.pack.fieldCompatibility",
            Dictation => "style.pack.dictationPromptTitle",
            Selection => "style.pack.selectionPromptTitle",
            Voice => "style.pack.voiceEditPromptTitle",
        }
    }
    fn height(self) -> f32 {
        match self {
            Self::Description => 86.,
            Self::Dictation => 210.,
            Self::Selection | Self::Voice => 150.,
            _ => 36.,
        }
    }
    fn placeholder(self) -> Option<&'static str> {
        Some(match self {
            Self::Author => "style.pack.fieldAuthorPlaceholder",
            Self::Tags => "style.pack.fieldTagsPlaceholder",
            Self::Model => "style.pack.fieldModelPlaceholder",
            Self::Compatibility => "style.pack.fieldCompatibilityPlaceholder",
            Self::Voice => "style.pack.voiceEditPromptPlaceholder",
            _ => return None,
        })
    }
    fn text(self, pack: &StylePack) -> std::borrow::Cow<'_, str> {
        use Property::*;
        let value: &str = match self {
            Name => &pack.name,
            Author => pack.author.as_deref().unwrap_or_default(),
            Version => &pack.version,
            Tags => return pack.tags.join(", ").into(),
            Description => &pack.description,
            Model => pack.recommended_model.as_deref().unwrap_or_default(),
            Compatibility => pack.compatible_app_version.as_deref().unwrap_or_default(),
            Dictation => &pack.prompt,
            Selection => &pack.selection_prompt,
            Voice => &pack.voice_edit_prompt,
        };
        value.into()
    }
    fn set(self, pack: &mut StylePack, text: String) {
        use Property::*;
        let optional = |value: String| (!value.is_empty()).then_some(value);
        match self {
            Name => pack.name = text,
            Author => pack.author = optional(text),
            Version => pack.version = text,
            Tags => {
                pack.tags = text
                    .split([',', '，'])
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(str::to_owned)
                    .collect()
            }
            Description => pack.description = text,
            Model => pack.recommended_model = optional(text),
            Compatibility => pack.compatible_app_version = optional(text),
            Dictation => pack.prompt = text,
            Selection => pack.selection_prompt = text,
            Voice => pack.voice_edit_prompt = text,
        }
    }
}

type Input = Entity<InputState>;
type Example = [Input; 3];
pub(super) struct Editor {
    initial: StylePack,
    draft: StylePack,
    fields: Vec<(Property, Input)>,
    examples: Vec<Example>,
    pub(super) saving: bool,
    problem: Option<SharedString>,
    preview: Option<StylePackRuntimeDiagnostics>,
    preview_error: Option<SharedString>,
    debounce: Option<Task<()>>,
    scroll: ScrollHandle,
    focused: Option<EntityId>,
    reveal: std::cell::Cell<Option<EntityId>>,
    opened: Instant,
    quit: bool,
}

impl Editor {
    fn dirty(&self) -> bool {
        self.draft != self.initial
    }
    fn inputs(&self) -> impl Iterator<Item = &Input> {
        self.fields
            .iter()
            .map(|(_, v)| v)
            .chain(self.examples.iter().flatten())
    }

    fn input(
        value: &str,
        hint: SharedString,
        multi: bool,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Input {
        let input = cx.new(|cx| {
            let i = InputState::new(w, cx)
                .default_value(value.to_string())
                .placeholder(hint);
            if multi { i.multi_line(true) } else { i }
        });
        cx.subscribe(&input, |s, state, e: &InputEvent, cx| match e {
            InputEvent::Change => s.style_change(&state, cx),
            InputEvent::Focus | InputEvent::Blur => {
                if let Some(editor) = &mut s.packs.editor {
                    let id = state.entity_id();
                    if matches!(e, InputEvent::Focus) {
                        editor.focused = Some(id);
                        editor.reveal.set(Some(id));
                    } else if editor.focused == Some(id) {
                        editor.focused = None;
                    }
                    cx.notify();
                }
            }
            InputEvent::PressEnter { .. } => {}
        })
        .detach();
        input
    }

    fn example(
        example: &StylePackExample,
        hint: SharedString,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Example {
        [
            Self::input(
                example.title.as_deref().unwrap_or_default(),
                hint,
                false,
                w,
                cx,
            ),
            Self::input(&example.input, SharedString::default(), true, w, cx),
            Self::input(&example.output, SharedString::default(), true, w, cx),
        ]
    }

    fn new(
        pack: StylePack,
        selection: bool,
        lang: crate::locale::Language,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        Self::new_with_opened(pack, selection, lang, Instant::now(), w, cx)
    }

    fn new_with_opened(
        pack: StylePack,
        selection: bool,
        lang: crate::locale::Language,
        opened: Instant,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        use Property::*;
        let fields = [
            Name,
            Author,
            Version,
            Tags,
            Description,
            Model,
            Compatibility,
            Dictation,
            Selection,
            Voice,
        ]
        .into_iter()
        .filter(|p| match p {
            Dictation => !selection,
            Selection | Voice => selection,
            _ => true,
        })
        .map(|p| {
            let hint = p.placeholder().map(|key| lang.t(key)).unwrap_or_default();
            (
                p,
                Self::input(&p.text(&pack), hint, p.height() > 36., w, cx),
            )
        })
        .collect();
        let examples = pack
            .examples
            .iter()
            .enumerate()
            .map(|(i, e)| Self::example(e, example_title(lang, i), w, cx))
            .collect();
        Self {
            draft: pack.clone(),
            initial: pack,
            fields,
            examples,
            saving: false,
            problem: None,
            preview: None,
            preview_error: None,
            debounce: None,
            scroll: ScrollHandle::new(),
            focused: None,
            reveal: Default::default(),
            opened,
            quit: false,
        }
    }

    fn change(&mut self, state: &Input, cx: &App) -> bool {
        if let Some((key, _)) = self.fields.iter().find(|(_, v)| v == state) {
            key.set(&mut self.draft, state.read(cx).value().to_string());
            return true;
        }
        for (i, fields) in self.examples.iter().enumerate() {
            if let Some(part) = fields.iter().position(|v| v == state) {
                let text = state.read(cx).value().to_string();
                let e = &mut self.draft.examples[i];
                match part {
                    0 => e.title = (!text.is_empty()).then_some(text),
                    1 => e.input = text,
                    _ => e.output = text,
                }
                return true;
            }
        }
        false
    }
}

fn example_title(lang: crate::locale::Language, i: usize) -> SharedString {
    lang.fmt(
        "style.pack.exampleTitlePlaceholder",
        &[("index", (i + 1).to_string())],
    )
}

impl Workspace {
    pub(crate) fn style_editor_open(&self) -> bool {
        self.packs.editor.is_some() || self.packs.creating
    }

    pub(crate) fn edit_style(
        &mut self,
        pack: Option<StylePack>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_dialog() || self.packs.creating {
            return;
        }
        if let Some(pack) = pack {
            if pack.kind == StylePackKind::Imported {
                self.open_style_editor(pack, w, cx);
            }
            return;
        }
        let opened = Instant::now();
        self.packs.creating = true;
        self.packs.creating_epoch += 1;
        self.packs.creating_opened = Some(opened);
        let epoch = self.packs.creating_epoch;
        self.ui.change_surface();
        w.focus(&self.focus);
        let mut template: StylePack =
            serde_json::from_value(DEFAULTS["template"].clone()).expect("shared style template");
        template.id.clear();
        template.name = self.t("style.pack.newName").to_string();
        template.description = self.t("style.pack.newDescription").to_string();
        let core = self.desktop.core.clone();
        let task = tokio::task::spawn_blocking(move || core.create_style_pack(template));
        let page = self.changed;
        cx.spawn_in(w, async move |view, cx| {
            let result = task
                .await
                .map_err(anyhow::Error::from)
                .and_then(|r| r.map_err(Into::into));
            let _ = view.update_in(cx, |s, w, cx| {
                let active = s.packs.creating && s.packs.creating_epoch == epoch;
                if active {
                    s.packs.creating = false;
                }
                let opened = if active {
                    s.packs.creating_opened.take().unwrap_or_else(Instant::now)
                } else {
                    Instant::now()
                };
                match result {
                    Ok(pack) => {
                        s.show_saved_style(&pack);
                        if active && s.page == Page::Styles && page == s.changed && !s.has_dialog()
                        {
                            s.open_style_editor_with_opened(pack, opened, false, w, cx);
                        } else if active {
                            s.ui.change_surface();
                            s.ui.refocus = true;
                        }
                        s.toast(s.t("style.pack.createSuccess"), false, cx)
                    }
                    Err(e) => {
                        if active {
                            s.ui.change_surface();
                            s.ui.refocus = true;
                        }
                        s.toast(
                            s.lang
                                .fmt("style.pack.createFailed", &[("err", e.to_string())]),
                            true,
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn show_saved_style(&mut self, pack: &StylePack) {
        if let Some(existing) = self.styles.iter_mut().find(|p| p.id == pack.id) {
            let active = existing.active;
            *existing = pack.clone();
            existing.active = active;
        } else {
            self.styles.push(pack.clone());
        }
    }
    pub(crate) fn open_style_editor(
        &mut self,
        pack: StylePack,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_style_editor_with_opened(pack, Instant::now(), true, w, cx);
    }
    pub(crate) fn style_editor_pack_id(&self) -> Option<&str> {
        self.packs.editor.as_ref().map(|e| e.draft.id.as_str())
    }
    fn open_style_editor_with_opened(
        &mut self,
        pack: StylePack,
        opened: Instant,
        change_surface: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if change_surface {
            self.ui.change_surface();
        }
        self.packs.editor_epoch = self.packs.editor_epoch.wrapping_add(1);
        self.packs.editor = Some(Editor::new_with_opened(
            pack,
            self.packs.selection,
            self.lang,
            opened,
            w,
            cx,
        ));
        w.focus(&self.focus);
        self.queue_style_preview(cx);
        if !self.prefs.marketplace_dev_login.trim().is_empty() {
            let core = self.desktop.core.clone();
            self.work(
                cx,
                async move { Ok(core.github_auth_status().await?.signed_in) },
                |s, r, _| s.packs.market.signed_in = r.unwrap_or(false),
            );
        }
        cx.notify();
    }

    fn style_change(&mut self, state: &Input, cx: &mut Context<Self>) {
        if let Some(editor) = self.packs.editor.as_mut()
            && editor.change(state, cx)
        {
            editor.problem = None;
            if editor
                .fields
                .iter()
                .any(|(key, input)| *key == Property::Dictation && input == state)
            {
                self.queue_style_preview(cx);
            }
            cx.notify();
        }
    }

    fn queue_style_preview(&mut self, cx: &mut Context<Self>) {
        if self.packs.selection {
            return;
        }
        let Some(editor) = &mut self.packs.editor else {
            return;
        };
        editor.debounce = Some(cx.spawn(async move |view, cx| {
            Timer::after(Duration::from_millis(220)).await;
            let Ok(Some((core, pack))) = view.read_with(cx, |s, _| {
                s.packs
                    .editor
                    .as_ref()
                    .map(|e| (s.desktop.core.clone(), e.draft.clone()))
            }) else {
                return;
            };
            let result =
                tokio::task::spawn_blocking(move || core.preview_style_pack_runtime(&pack)).await;
            let _ = view.update(cx, |s, cx| {
                if let Some(e) = &mut s.packs.editor {
                    match result {
                        Ok(preview) => {
                            e.preview = Some(preview);
                            e.preview_error = None;
                        }
                        Err(error) => {
                            e.preview = None;
                            e.preview_error = Some(s.lang.fmt(
                                "style.pack.runtimePreviewFailed",
                                &[("err", error.to_string())],
                            ));
                        }
                    }
                    cx.notify();
                }
            });
        }));
    }

    fn add_style_example(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.packs.editor.as_mut().filter(|e| !e.saving) else {
            return;
        };
        let example = StylePackExample::default();
        let hint = example_title(self.lang, e.examples.len());
        let fields = Editor::example(&example, hint, w, cx);
        fields[0].update(cx, |i, cx| i.focus(w, cx));
        e.examples.push(fields);
        e.draft.examples.push(example);
        e.scroll.scroll_to_bottom();
        cx.notify();
    }

    fn insert_style_example(
        &mut self,
        index: usize,
        example: StylePackExample,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(e) = self.packs.editor.as_mut().filter(|e| !e.saving) else {
            return;
        };
        let pos = index.min(e.examples.len());
        let hint = example_title(self.lang, pos);
        let fields = Editor::example(&example, hint, w, cx);
        e.examples.insert(pos, fields);
        e.draft.examples.insert(pos, example);
        for (idx, group) in e.examples.iter().enumerate().skip(pos) {
            group[0].update(cx, |v, cx| {
                v.set_placeholder(example_title(self.lang, idx), w, cx)
            });
        }
        cx.notify();
    }

    fn remove_style_example(&mut self, key: EntityId, w: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.packs.editor.as_mut().filter(|e| !e.saving) else {
            return;
        };
        let Some(i) = e
            .examples
            .iter()
            .position(|group| group[0].entity_id() == key)
        else {
            return;
        };
        let focused = e.examples[i]
            .iter()
            .any(|v| v.read(cx).focus_handle(cx).is_focused(w));
        e.examples.remove(i);
        let removed = e.draft.examples.remove(i);
        for (index, group) in e.examples.iter().enumerate().skip(i) {
            group[0].update(cx, |v, cx| {
                v.set_placeholder(example_title(self.lang, index), w, cx)
            });
        }
        if focused {
            if let Some(group) = e.examples.get(i).or(e.examples.last()) {
                group[0].update(cx, |v, cx| v.focus(w, cx));
            } else {
                w.focus(&self.focus);
            }
        }
        let epoch = self.packs.editor_epoch;
        self.toast_undo(
            self.t("desktop.exampleRemoved"),
            std::rc::Rc::new(move |s, w, cx| {
                if s.packs.editor_epoch != epoch || s.packs.editor.is_none() {
                    return;
                }
                s.insert_style_example(i, removed.clone(), w, cx);
            }),
            cx,
        );
        cx.notify();
    }

    pub(crate) fn restore_style(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.packs.editor.as_ref().filter(|e| !e.saving) else {
            return;
        };
        let epoch = self.packs.editor_epoch;
        let prev_draft = e.draft.clone();
        let pack = self
            .styles
            .iter()
            .find(|p| p.id == e.initial.id)
            .unwrap_or(&e.initial)
            .clone();
        let initial_pack = pack.clone();
        self.replace_style_form(pack, w, cx);
        self.toast_undo(
            self.t("desktop.draftReverted"),
            std::rc::Rc::new(move |s, w, cx| {
                if s.packs.editor_epoch != epoch || s.packs.editor.is_none() {
                    return;
                }
                s.replace_style_form(prev_draft.clone(), w, cx);
                if let Some(ed) = s.packs.editor.as_mut() {
                    ed.initial = initial_pack.clone();
                }
            }),
            cx,
        );
    }
    fn replace_style_form(&mut self, pack: StylePack, w: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.packs.editor.as_mut() else {
            return;
        };
        let focused = e
            .inputs()
            .position(|v| v.read(cx).focus_handle(cx).is_focused(w));
        let mut next = Editor::new(pack, self.packs.selection, self.lang, w, cx);
        next.scroll = e.scroll.clone();
        next.opened = e.opened;
        next.quit = e.quit;
        if let Some(index) = focused
            && let Some(input) = next.inputs().nth(index)
        {
            input.update(cx, |v, cx| v.focus(w, cx));
        }
        *e = next;
        self.queue_style_preview(cx);
        cx.notify();
    }

    pub(crate) fn style_fields(&self) -> impl Iterator<Item = &Input> {
        self.packs
            .editor
            .iter()
            .filter(|e| !e.saving)
            .flat_map(|e| e.inputs())
    }

    pub(crate) fn save_style(&mut self, publish: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.save_style_with(publish, false, w, cx);
    }

    pub(super) fn save_style_with(
        &mut self,
        publish: bool,
        export: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(e) = self.packs.editor.as_mut().filter(|e| !e.saving) else {
            return;
        };
        if !e.dirty() {
            let id = e.initial.id.clone();
            if publish {
                self.publish(&id, None, w, cx);
            }
            if export {
                self.export_style(&id, cx);
            }
            return;
        }
        e.saving = true;
        e.problem = None;
        let core = self.desktop.core.clone();
        let draft = e.draft.clone();
        let id = draft.id.clone();
        let task = tokio::task::spawn_blocking(move || core.update_style_pack_if_current(draft));
        cx.spawn_in(w, async move |view, cx| {
            let result = task
                .await
                .map_err(anyhow::Error::from)
                .and_then(|r| r.map_err(Into::into));
            let _ = view.update_in(cx, |s, w, cx| {
                let Some(e) = s.packs.editor.as_mut().filter(|e| e.initial.id == id) else {
                    return;
                };
                e.saving = false;
                match result {
                    Ok(saved) => {
                        let mut submitted = e.draft.clone();
                        submitted.updated_at = saved.updated_at.clone();
                        if submitted == saved {
                            e.initial = saved.clone();
                            e.draft = submitted;
                        } else {
                            s.replace_style_form(saved.clone(), w, cx);
                        }
                        s.show_saved_style(&saved);
                        if !export {
                            s.toast(s.t("style.pack.saveSuccess"), false, cx);
                        }
                        if publish && !s.packs.editor.as_ref().is_some_and(|e| e.quit) {
                            s.publish(&saved.id, None, w, cx);
                        }
                        if export {
                            s.export_style(&saved.id, cx);
                        }
                    }
                    Err(err) => {
                        e.quit = false;
                        let conflict = err
                            .downcast_ref::<openless_core::BackendError>()
                            .is_some_and(|e| e.message == "stylePackChanged");
                        e.problem = Some(if conflict {
                            s.lang.t("desktop.styleChanged")
                        } else {
                            s.lang
                                .fmt("style.pack.saveFailed", &[("err", err.to_string())])
                        });
                        if conflict {
                            s.reload(cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn finish_style_editor(&mut self, cx: &mut Context<Self>) {
        if self.packs.editor.take().is_some() {
            self.packs.editor_epoch = self.packs.editor_epoch.wrapping_add(1);
            self.ui.change_surface();
            self.ui.refocus = true;
            cx.notify();
        }
    }

    pub(crate) fn close_style_editor(
        &mut self,
        quit: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.packs.editor.is_none() && self.packs.creating {
            self.packs.creating = false;
            self.packs.creating_opened = None;
            self.packs.creating_epoch += 1;
            self.ui.change_surface();
            self.ui.refocus = true;
            cx.notify();
            if quit {
                self.request_quit(cx);
            }
            return;
        }
        let Some(e) = self.packs.editor.as_ref().filter(|e| !e.saving) else {
            return;
        };
        if !e.dirty() {
            self.finish_style_editor(cx);
            if quit {
                self.request_quit(cx);
            }
            return;
        }
        self.destructive(
            self.t("desktop.discard"),
            self.t("style.pack.discardCloseConfirm"),
            self.t("desktop.discard"),
            w,
            cx,
            move |s, _, cx| {
                s.confirmed(cx);
                s.finish_style_editor(cx);
                if quit {
                    s.request_quit(cx);
                }
            },
        );
    }

    #[cfg(not(target_os = "linux"))]
    pub(crate) fn style_editor_dirty(&self) -> bool {
        self.packs.editor.as_ref().is_some_and(|e| e.dirty())
    }

    #[cfg(not(target_os = "linux"))]
    pub(crate) fn has_unsaved_style_draft(&self) -> bool {
        self.packs
            .editor
            .as_ref()
            .is_some_and(|e| e.dirty() || e.saving)
            || self.packs.creating
    }

    pub(crate) fn guard_style_quit(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(e) = &mut self.packs.editor
            && (e.dirty() || e.saving || self.ui.dialog_visible())
        {
            if !self.ui.dialog_visible() {
                e.quit = true;
                cx.notify();
            }
            return true;
        }
        false
    }

    pub(crate) fn check_style_quit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(e) = &mut self.packs.editor
            && e.quit
            && !e.saving
            && !self.ui.dialog_visible()
        {
            e.quit = false;
            self.close_style_editor(true, w, cx);
        }
    }
}
