use super::*;
use openless_capsule::{picker, style_menu as menu};

#[derive(Clone)]
struct OptionRow {
    id: String,
    title: SharedString,
    selected: bool,
}

#[derive(Clone)]
pub(super) struct PickerSnapshot {
    pub kind: Picker,
    rows: Vec<OptionRow>,
    cursor: usize,
    scroll: ScrollHandle,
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

impl Options {
    pub(super) fn snapshot(&self) -> PickerSnapshot {
        PickerSnapshot {
            kind: self.kind,
            rows: self.rows.clone(),
            cursor: self.cursor,
            scroll: self.scroll.clone(),
        }
    }
}

impl Drop for Options {
    fn drop(&mut self) {
        if let Some(owner) = self.owner.take() {
            menu::close(&owner.window_label, owner.session_id, &owner.menu_id);
        }
    }
}

fn format_language_option(lang: Language, native_name: &str) -> SharedString {
    format!("{} {native_name}", lang.t("capsule.translateTo")).into()
}

fn clamp_picker_bounds(viewport_w: f32, viewport_h: f32, metrics: CapsuleMetrics) -> (f32, f32) {
    let width = metrics.picker_width.min((viewport_w - 16.).max(120.));
    let available_h = (viewport_h - metrics.picker_bottom - 4.).max(0.);
    let min_h = metrics.picker_row_height.min(viewport_h.max(0.));
    let max_h = metrics.picker_max_height.min(available_h.max(min_h));
    (width, max_h)
}

impl Panel {
    pub(super) fn stash_closing_picker(&mut self) {
        if let Some(active) = self.picker.take() {
            self.closing_picker = (!self.reduced).then(|| active.snapshot());
        }
    }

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
            self.stash_closing_picker();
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
                let (configured_targets, _) = core.list_translation_targets();
                let catalog_names: Vec<String> = openless_core::language_catalog::catalog_entries()
                    .into_iter()
                    .map(|(_, native_name)| native_name)
                    .collect();
                picker::translation_options(
                    &target.target_language,
                    &configured_targets,
                    &target.working_languages,
                    &catalog_names,
                )
                .into_iter()
                .map(|option| OptionRow {
                    selected: option.selected,
                    title: format_language_option(self.lang, &option.id),
                    id: option.id,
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
        self.closing_picker = None;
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
            self.stash_closing_picker();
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
                self.stash_closing_picker();
            }
            menu::Event::Key(e) if e.menu_id == owner.menu_id && menu::is_owner(&e) => {
                let n = active.rows.len();
                if n == 0 {
                    return;
                }
                match e.key {
                    menu::Key::ArrowUp => active.cursor = (active.cursor + n - 1) % n,
                    menu::Key::ArrowDown => active.cursor = (active.cursor + 1) % n,
                    menu::Key::Enter if !e.repeat => {
                        let cursor = active.cursor;
                        return self.choose(cursor, cx);
                    }
                    menu::Key::Escape if !e.repeat => {
                        self.stash_closing_picker();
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
        if !self.reduced {
            self.closing_picker = Some(active.snapshot());
        }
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

    pub(super) fn render_picker_snapshot(
        &self,
        snapshot: &PickerSnapshot,
        session: Option<SessionId>,
        colors: CapsuleColors,
        interactive: bool,
        viewport: Size<Pixels>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let kind = snapshot.kind;
        let m = self.metrics;
        let (picker_w, picker_max_h) =
            clamp_picker_bounds(f32::from(viewport.width), f32::from(viewport.height), m);
        let rows = snapshot.rows.iter().enumerate().map(|(i, option)| {
            let highlighted = snapshot.cursor == i;
            let row_bg = if highlighted {
                colors.picker_row_highlighted
            } else {
                colors.picker_row_bg
            };
            row()
                .id(("option", i))
                .h(px(m.picker_row_height))
                .gap(px((7. * m.scale).round().max(5.)))
                .px(px((8. * m.scale).round().max(6.)))
                .flex_shrink_0()
                .rounded(px((8. * m.scale).round().max(6.)))
                .bg(row_bg)
                .when(interactive, |s| {
                    s.cursor_pointer()
                        .hover(move |s| s.bg(colors.picker_row_hover))
                        .active(move |s| s.bg(colors.picker_row_active))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(target_session) = session
                                && s.frame.interactive
                                && !s.frame.leaving
                                && s.picker
                                    .as_ref()
                                    .is_some_and(|m| m.session == target_session && m.kind == kind)
                            {
                                s.choose(i, cx);
                            }
                        }))
                })
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .whitespace_nowrap()
                        .text_size(px(m.status_font))
                        .line_height(px(m.status_line_height))
                        .text_color(if highlighted {
                            colors.accent_text
                        } else {
                            colors.text
                        })
                        .text_ellipsis()
                        .overflow_hidden()
                        .child(option.title.clone()),
                )
                .when(option.selected, |s| {
                    s.child(super::capsule_icon(
                        "check",
                        m.picker_icon,
                        colors.accent_text,
                    ))
                })
        });
        col()
            .id("picker")
            .when(interactive, |d| self.regions.mark(d))
            .absolute()
            .bottom(px(m.picker_bottom))
            .w(px(picker_w))
            .max_h(px(picker_max_h))
            .rounded(px((15. * m.scale).round().max(11.)))
            .bg(colors.picker_bg)
            .border_1()
            .border_color(colors.picker_border)
            .shadow(vec![shadow(colors.dark)])
            .occlude()
            .p(px((6. * m.scale).round().max(4.)))
            .child(
                crate::ui::OverlayScroll::new(
                    "picker-options",
                    self.palette_cache
                        .map_or_else(|| Palette::new(colors.dark), |(_, p)| p),
                    col().children(rows),
                )
                .surface(colors.picker_bg)
                .track_scroll(&snapshot.scroll)
                .fit_content(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{CapsuleMetrics, Language, clamp_picker_bounds, format_language_option};

    #[test]
    fn format_language_option_matches_locale_prefix() {
        assert_eq!(
            format_language_option(Language::new("zh-CN"), "English").as_ref(),
            "翻译为 English"
        );
        assert_eq!(
            format_language_option(Language::new("en"), "English").as_ref(),
            "Translate to English"
        );
    }

    #[test]
    fn clamp_picker_bounds_keeps_menu_inside_narrow_and_short_stages() {
        let m = CapsuleMetrics::for_scale(1.0);
        assert_eq!(
            clamp_picker_bounds(460., 172., m),
            (m.picker_width, m.picker_max_height)
        );
        let (narrow_w, short_h) = clamp_picker_bounds(200., 120., m);
        assert_eq!(narrow_w, 184.);
        assert!(short_h <= 120. - m.picker_bottom - 4.);
        assert!(narrow_w <= 200.);
    }
}
