use openless_core::SessionId;
use serde::Deserialize;

#[derive(Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Editor {
    pub conversation_id: String,
    pub mount_id: String,
    pub editor_id: String,
    pub revision: u64,
    pub editable: bool,
    pub selection_start: u32,
    pub selection_end: u32,
}

#[derive(Clone)]
pub struct Target {
    pub focus_epoch: u64,
    pub editor: Editor,
}

impl Target {
    pub fn matches(&self, current: &Self) -> bool {
        self.focus_epoch == current.focus_epoch
            && self.editor.editable
            && self.editor == current.editor
    }
}

#[derive(Clone)]
pub struct Delivery {
    pub recording_id: SessionId,
    pub target: Target,
    pub text: String,
}
