//! A window close, navigation or app quit is a continuation of the same dismissal
//! decision as Back and Escape. The discard action belongs to the new dialog id.
use crate::{Desktop, ui::*};
use openless_facade::Revision;
use std::rc::Rc;

#[derive(Clone, Copy)]
enum Editor {
    Style(Revision),
    Strategy,
}
impl Editor {
    fn clear(self, d: &mut Desktop) {
        match self {
            Self::Style(_) => d.clear_style_editor(),
            Self::Strategy => d.clear_strategy_editor(),
        }
    }
    fn resume(self, d: &mut Desktop) {
        match self {
            Self::Style(revision) => d.show_style_editor(revision),
            Self::Strategy => d.show_strategy_editor(),
        }
    }
    fn warning(self) -> &'static str {
        match self {
            Self::Style(_) => "style.pack.discardCloseConfirm",
            Self::Strategy => "desktop.discardHint",
        }
    }
}

impl Desktop {
    fn active_editor(&self) -> Option<(Editor, bool)> {
        self.style_session()
            .map(|(revision, dirty)| (Editor::Style(revision), dirty))
            .or_else(|| self.strategy_dirty().map(|dirty| (Editor::Strategy, dirty)))
    }
    pub(crate) fn main_close_blocked(&self) -> bool {
        self.style_submitting() || self.active_editor().is_some_and(|(_, dirty)| dirty)
    }
    pub(crate) fn request_editor_close(&mut self) {
        self.guard_editor_exit(|_| {})
    }
    pub(crate) fn guard_editor_exit(&mut self, after: impl Fn(&mut Desktop) + 'static) {
        if self.style_submitting() {
            return;
        }
        let Some((editor, dirty)) = self.active_editor() else {
            after(self);
            return;
        };
        if !dirty {
            editor.clear(self);
            after(self);
            return;
        }
        let after = Rc::new(after);
        self.dialog_with_cancel(
            "desktop.discard",
            move |_, u| {
                let next = after.clone();
                vec![
                    u.label(editor.warning()),
                    u.footer(vec![
                        u.button("common.cancel", Button::Secondary, Self::cancel_dialog),
                        u.button("desktop.discard", Button::Destructive, move |d| {
                            editor.clear(d);
                            next(d);
                        }),
                    ]),
                ]
            },
            move |d| editor.resume(d),
        );
        self.present_as(DialogStyle::Confirm)
    }
}
