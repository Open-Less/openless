use super::*;
use openless_capsule::{picker, style_menu as menu};

struct OptionRow {
    id: String,
    title: SharedString,
    selected: bool,
}

pub(super) struct Options {
    pub kind: Picker,
    session: SessionId,
    epoch: Option<u64>,
    owner: Option<menu::Owner>,
    rows: Vec<OptionRow>,
    cursor: usize,
    scroll: ScrollHandle,
}

impl Drop for Options {
    fn drop(&mut self) {
        if let Some(owner) = self.owner.take() {
            menu::close(&owner.window_label, owner.session_id, &owner.menu_id);
        }
    }
}

impl Panel {
    pub(super) fn valid_picker(&self, frame: &Frame) -> bool {
        let Some(active) = &self.picker else {
            return true;
        };
        match active.kind {
            Picker::Language => frame.state.translation_active,
            Picker::Style => {
                frame.state.skip_auto_style
                    && active.epoch == Some(self.desktop.core.dictation_style_epoch())
            }
        }
    }

    pub(in crate::capsule) fn active_picker(&self) -> Option<Picker> {
        self.picker.as_ref().map(|v| v.kind)
    }

    pub(in crate::capsule) fn set_picker(
        &mut self,
        session: SessionId,
        kind: Picker,
        open: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.session() != Some(session) || self.frame.leaving {
            return false;
        }
        if open == (self.active_picker() == Some(kind)) {
            return true;
        }
        if open {
            if self.open_picker(kind, None).is_none() {
                return false;
            }
        } else {
            self.picker = None;
        }
        cx.notify();
        true
    }

    pub(super) fn toggle_picker(&mut self, kind: Picker, cx: &mut Context<Self>) {
        if let Some(session) = self.session() {
            self.set_picker(session, kind, self.active_picker() != Some(kind), cx);
        }
    }

    fn open_picker(&mut self, kind: Picker, request: Option<&menu::Request>) -> Option<()> {
        if !self.frame.interactive
            || self.frame.leaving
            || self.frame.state.warming
            || self.frame.state.phase != "recording"
        {
            return None;
        }
        let session = self.session()?;
        let core = &self.desktop.core;
        let mut epoch = None;
        let rows: Vec<_> = match kind {
            Picker::Language => {
                let target = core
                    .dictation_translation_target()
                    .filter(|t| t.session_id == session && t.mutable)?;
                target
                    .working_languages
                    .into_iter()
                    .map(|name| OptionRow {
                        selected: name == target.target_language,
                        title: name.clone().into(),
                        id: name,
                    })
                    .collect()
            }
            Picker::Style => {
                let (target, revision, enabled) = core.dictation_style_target_with_epoch()?;
                if !enabled
                    || !self.frame.state.skip_auto_style
                    || target.session_id != session
                    || !target.mutable
                    || !target.skip_auto_style
                {
                    return None;
                }
                if request.is_some_and(|r| {
                    r.session_id != session || target.selection != DictationStyleSelection::SkipAuto
                }) {
                    return None;
                }
                epoch = Some(revision);
                let preferred = if request.is_some() {
                    target.polish_style_pack_id.as_ref().filter(|id| {
                        target
                            .available_styles
                            .iter()
                            .any(|s| s.enabled && s.id == **id)
                    })
                } else {
                    None
                };
                let selected = preferred.or(target.style_pack_id.as_ref());
                target
                    .available_styles
                    .into_iter()
                    .filter(|s| s.enabled)
                    .map(|s| OptionRow {
                        selected: selected == Some(&s.id),
                        title: self.lang.style_label(&s),
                        id: s.id,
                    })
                    .collect()
            }
        };
        if rows.is_empty() {
            return None;
        }
        let cursor = rows.iter().position(|item| item.selected).unwrap_or(0);
        let scroll = ScrollHandle::new();
        scroll.scroll_to_item(cursor);
        let owner = picker::dispatch(core, session, true, kind == Picker::Style, || {
            let Some(request) = request else {
                return Ok(None);
            };
            let request = Some(request.request_id.as_str());
            let owner = menu::reservation("capsule", session, request)?;
            menu::commit(owner.clone(), request)?;
            Ok(Some(owner))
        })
        .ok()?;
        self.picker = Some(Options {
            kind,
            session,
            epoch,
            owner,
            rows,
            cursor,
            scroll,
        });
        Some(())
    }

    pub(in crate::capsule) fn accept_request(
        &mut self,
        request: &menu::Request,
        cx: &mut Context<Self>,
    ) {
        if self.open_picker(Picker::Style, Some(request)).is_some() {
            cx.notify();
        }
    }

    pub(in crate::capsule) fn dismiss_picker(
        &mut self,
        session: SessionId,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .picker
            .as_ref()
            .is_some_and(|picker| picker.session == session)
        {
            self.picker = None;
            cx.notify();
            return true;
        }
        false
    }

    pub(in crate::capsule) fn menu_event(&mut self, event: menu::Event, cx: &mut Context<Self>) {
        let Some(active) = self.picker.as_mut() else {
            return;
        };
        let Some(owner) = &active.owner else { return };
        match event {
            menu::Event::Closed(e)
                if e.session_id == owner.session_id && e.menu_id == owner.menu_id =>
            {
                self.picker = None;
            }
            menu::Event::Key(e) if e.menu_id == owner.menu_id && menu::is_owner(&e) => {
                let n = active.rows.len();
                match e.key {
                    menu::Key::ArrowUp => active.cursor = (active.cursor + n - 1) % n,
                    menu::Key::ArrowDown => active.cursor = (active.cursor + 1) % n,
                    menu::Key::Enter if !e.repeat => {
                        let cursor = active.cursor;
                        return self.choose(cursor, cx);
                    }
                    menu::Key::Escape if !e.repeat => {
                        self.picker = None;
                        cx.notify();
                        return;
                    }
                    _ => return,
                }
                active.scroll.scroll_to_item(active.cursor);
            }
            _ => return,
        }
        cx.notify();
    }

    fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(active) = self.picker.take() else {
            return;
        };
        cx.notify();
        if self.session() != Some(active.session)
            || !self.frame.interactive
            || self.frame.leaving
            || active
                .owner
                .as_ref()
                .is_some_and(|owner| !menu::owner_current(owner))
        {
            return;
        }
        let Some(option) = active.rows.get(index) else {
            return;
        };
        let core = &self.desktop.core;
        let result = match active.kind {
            Picker::Language => core
                .select_dictation_translation_target(active.session, option.id.clone())
                .map(|_| ()),
            Picker::Style => {
                let Some(epoch) = active.epoch else { return };
                core.select_picker_style(active.session, epoch, option.id.clone())
                    .map(|_| ())
            }
        };
        if let Err(error) = result {
            log::warn!("Capsule selection failed: {:?}", error.code);
            let key = match active.kind {
                Picker::Language => "capsule.translationChangeFailed",
                Picker::Style => "capsule.styleChangeFailed",
            };
            self.picker_notice = Some(self.lang.t(key));
            self.picker_notice_task = Some(cx.spawn(async move |this, cx| {
                Timer::after(std::time::Duration::from_millis(3500)).await;
                let _ = this.update(cx, |s, cx| {
                    s.picker_notice = None;
                    s.picker_notice_task = None;
                    cx.notify();
                });
            }));
            cx.notify();
        }
    }

    pub(super) fn picker_view(&self, p: Palette, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let active = self.picker.as_ref()?;
        let session = active.session;
        let kind = active.kind;
        let m = self.metrics;
        let rows = active.rows.iter().enumerate().map(|(i, option)| {
            let highlighted = active.cursor == i;
            row()
                .id(("option", i))
                .h(px(m.picker_row_height))
                .gap(px((7. * m.scale).round().max(5.)))
                .px(px((8. * m.scale).round().max(6.)))
                .flex_shrink_0()
                .rounded(px((8. * m.scale).round().max(6.)))
                .cursor_pointer()
                .when(highlighted, |s| s.bg(p.blue.opacity(0.12)))
                .hover(move |s| s.bg(p.blue.opacity(0.1)))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .whitespace_nowrap()
                        .text_size(px(m.status_font))
                        .line_height(px(m.status_line_height))
                        .text_color(if highlighted { p.blue } else { p.text })
                        .text_ellipsis()
                        .overflow_hidden()
                        .child(option.title.clone()),
                )
                .when(option.selected, |s| {
                    s.child(super::capsule_icon("check", m.picker_icon, p.blue))
                })
                .on_click(cx.listener(move |s, _, _, cx| {
                    cx.stop_propagation();
                    if s.picker
                        .as_ref()
                        .is_some_and(|m| m.session == session && m.kind == kind)
                    {
                        s.choose(i, cx);
                    }
                }))
        });
        Some(
            col()
                .id("picker")
                .map(|d| self.regions.mark(d))
                .absolute()
                .bottom(px(m.picker_bottom))
                .w(px(m.picker_width))
                .max_h(px(m.picker_max_height))
                .rounded(px((15. * m.scale).round().max(11.)))
                .bg(p.bg)
                .border_1()
                .border_color(p.line)
                .shadow(vec![shadow(p.dark)])
                .occlude()
                .p(px((6. * m.scale).round().max(4.)))
                .child(
                    col()
                        .id("picker-options")
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&active.scroll)
                        .children(rows),
                ),
        )
    }
}
