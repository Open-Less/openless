//! Keyboard scope follows the visible controls, including disabled primary actions.
use crate::{Desktop, Surface, shell::Page, ui::*};
use openless_desktop_ui_kit::Shortcut;

const ROUTES: [Page; 9] = [
    Page::Overview,
    Page::History,
    Page::Vocabulary,
    Page::Styles,
    Page::Marketplace,
    Page::Routing,
    Page::Corrections,
    Page::Translation,
    Page::Notes,
];

fn form_action(items: &[Control], dialog: Id) -> Option<Id> {
    const SAVE_KEYS: [&str; 10] = [
        "style.pack.save",
        "style.pack.saveCopy",
        "settings.channels.done",
        "channelEditor.save",
        "common.add",
        "vocab.editSave",
        "vocabGroups.confirmImport",
        "vocab.corrections.add",
        "vocab.corrections.save",
        "common.save",
    ];
    items
        .iter()
        .filter(|item| item.enabled)
        .find_map(|item| match &item.kind {
            Kind::Group(_, children) => form_action(children, dialog),
            Kind::Button(Button::Primary)
                if SAVE_KEYS
                    .iter()
                    .any(|key| item.id == identity((dialog, *key))) =>
            {
                Some(item.id)
            }
            _ => None,
        })
}
impl Desktop {
    pub(crate) fn install_commands(&mut self, scene: &mut Scene, matches: Vec<Id>) {
        use Shortcut::*;
        self.commands.clear();
        self.form_action = None;
        if let Some(dialog) = &scene.dialog {
            if matches!(scene.dialog_style, DialogStyle::Sheet { .. }) {
                self.commands.push(Gallery)
            }
            if !matches!(
                scene.dialog_style,
                DialogStyle::Confirm | DialogStyle::Video
            ) && let Some(id) = form_action(&dialog.body, dialog.id)
            {
                self.form_action = Some((dialog.id, id));
                self.commands.push(CommandEnter);
                if self.modal.as_ref().is_some_and(|m| {
                    matches!(
                        m.title,
                        "style.pack.editorTitle"
                            | "settings.channels.createTitle"
                            | "settings.channels.editTitle"
                    )
                }) {
                    self.commands.push(Save)
                }
            }
        } else if !self.guide.active()
            && (matches!(
                self.lifecycle,
                openless_facade::lifecycle::LifecycleState::Running { .. }
            ) || matches!(
                self.lifecycle,
                openless_facade::lifecycle::LifecycleState::AwaitingPermissions(_)
            ) && self.guide.left())
        {
            self.commands.extend((1..=9).map(Navigate));
            self.commands.extend([Usage, Gallery, MotionTuning]);
            match self.nav.page {
                Page::Vocabulary | Page::Styles if self.library.is_some() => {
                    self.commands.push(New)
                }
                Page::Settings => self.settings_commands(scene, matches),
                _ => {}
            }
        }
        scene.shortcuts.clone_from(&self.commands)
    }
    pub(crate) fn invoke(&mut self, command: Shortcut) {
        use Shortcut::*;
        match command {
            Save | CommandEnter => {
                if let Some((scope, id)) = self.form_action
                    && self.modal.as_ref().is_some_and(|m| m.id == scope)
                {
                    self.input(Surface::Main, Intent::Activate(id))
                }
            }
            Gallery => {
                if self.gallery_open() {
                    self.cancel_dialog()
                } else if self.modal.is_none() {
                    self.open_gallery()
                }
            }
            _ if self.modal.is_some() || self.guide.active() => {}
            Navigate(index) => {
                if let Some(&page) = ROUTES.get(index.wrapping_sub(1) as usize) {
                    self.go(page)
                }
            }
            Usage => self.go(Page::Usage),
            Find => self.focus = Some(identity("uiRefinement.shortcutsSearch")),
            MotionTuning => self.toggle_motion(),
            New => match self.nav.page {
                Page::Vocabulary => self.word_dialog(None),
                Page::Styles => self.edit_style(None),
                Page::Settings => self.new_service(),
                _ => {}
            },
        }
    }
}
