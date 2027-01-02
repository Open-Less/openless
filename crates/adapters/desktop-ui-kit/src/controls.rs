use crate::std::prelude::rust_2024::*;
use crate::{
    Scale, Theme,
    std::{format, vec},
};

pub type Id = u64;

/// IDs are stable across revisions and unique within a window, including its dialog.
#[derive(Clone)]
pub struct Scene {
    pub body: Vec<Control>,
    pub dialog: Option<Dialog>,
    pub theme: Theme,
    pub scale: Scale,
    pub reduce_motion: bool,
}
impl Scene {
    pub fn new(body: Vec<Control>) -> Self {
        Self {
            body,
            dialog: None,
            theme: Theme::Light,
            scale: Scale::default(),
            reduce_motion: false,
        }
    }
}

#[derive(Clone)]
pub struct Dialog {
    pub id: Id,
    pub title: String,
    pub body: Vec<Control>,
}

#[derive(Clone)]
pub struct Control {
    pub id: Id,
    pub label: String,
    pub kind: Kind,
    pub enabled: bool,
}
impl Control {
    pub fn new(id: Id, label: impl Into<String>, kind: Kind) -> Self {
        Self {
            id,
            label: label.into(),
            kind,
            enabled: true,
        }
    }
    pub fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }
}

#[derive(Clone, Copy)]
pub enum Tone {
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
    Muted,
}
#[derive(Clone, Copy)]
pub enum Button {
    Primary,
    Secondary,
    Ghost,
    Destructive,
    Subtle,
}
#[derive(Clone)]
pub enum Kind {
    Button(Button),
    TextInput {
        value: String,
        placeholder: String,
    },
    Dropdown {
        choices: Vec<String>,
        selected: Option<usize>,
    },
    Row(String),
    Section {
        expanded: bool,
        children: Vec<Control>,
    },
    Tag(Tone),
    Toast(Tone),
    Empty(String),
    Skeleton,
    Playback {
        playing: bool,
        position_ms: u64,
        duration_ms: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Button,
    TextField,
    ComboBox,
    Disclosure,
    Text,
    Status,
    Progress,
    Playback,
    Dialog,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Accessible<'a> {
    pub id: Id,
    pub name: &'a str,
    pub role: Role,
    pub disabled: bool,
    pub expanded: Option<bool>,
    pub focused: bool,
    pub value: Option<String>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Tab,
    BackTab,
    Enter,
    Space,
    Escape,
    Up,
    Down,
    Left,
    Right,
}

pub enum Input {
    Key(Key),
    Press(Id),
    Edit(Id, String),
    Choose(Id, usize),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Intent {
    Activate(Id),
    Dismiss(Id),
    Edit(Id, String),
    Select(Id, usize),
    Seek(Id, u64),
}

impl Kind {
    pub(crate) fn interactive(&self) -> bool {
        !matches!(self, Self::Tag(_) | Self::Empty(_) | Self::Skeleton)
    }

    pub(crate) fn editable(&self) -> bool {
        matches!(self, Self::TextInput { .. } | Self::Dropdown { .. })
    }

    fn role(&self) -> Role {
        match self {
            Self::Button(_) | Self::Row(_) => Role::Button,
            Self::TextInput { .. } => Role::TextField,
            Self::Dropdown { .. } => Role::ComboBox,
            Self::Section { .. } => Role::Disclosure,
            Self::Tag(_) | Self::Empty(_) => Role::Text,
            Self::Toast(_) => Role::Status,
            Self::Skeleton => Role::Progress,
            Self::Playback { .. } => Role::Playback,
        }
    }
}

struct Search {
    query: String,
    active: usize,
}

/// Shared input routing for pointer events, committed editor changes and keyboard navigation.
/// Only ephemeral focus and menu state live here. The next scene owns every saved value.
pub struct Interface {
    pub(crate) scene: Scene,
    focus: Option<Id>,
    restore: Option<Id>,
    search: Option<Search>,
}

impl Interface {
    pub fn new(scene: Scene) -> Self {
        let mut ui = Self {
            scene: Scene::new(vec![]),
            focus: None,
            restore: None,
            search: None,
        };
        ui.update(scene);
        ui
    }
    pub fn update(&mut self, scene: Scene) {
        let old = self.scene.dialog.as_ref().map(|d| d.id);
        let new = scene.dialog.as_ref().map(|d| d.id);
        self.scene = scene;
        if old != new {
            self.search = None;
            if old.is_none() {
                self.restore = self.focus;
            }
            self.focus = if new.is_some() {
                self.tab_stops().first().copied()
            } else {
                self.restore.take()
            };
        }
        if self.focus.is_some() && self.target().is_none() {
            self.search = None;
            self.focus = self.tab_stops().first().copied();
        }
        if !matches!(self.target(), Some(Kind::Dropdown { .. })) {
            self.search = None;
        } else {
            let count = self.options().len();
            if let Some(search) = self.search.as_mut() {
                search.active = search.active.min(count.saturating_sub(1));
            }
        }
    }

    pub fn focused(&self) -> Option<Id> {
        self.focus
    }

    fn visible(&self) -> Vec<(&Control, bool)> {
        fn walk<'a>(items: &'a [Control], active: bool, out: &mut Vec<(&'a Control, bool)>) {
            for control in items {
                let enabled = active && control.enabled;
                out.push((control, enabled));
                if let Kind::Section {
                    expanded: true,
                    children,
                } = &control.kind
                {
                    walk(children, enabled, out);
                }
            }
        }
        let mut out = vec![];
        let body = self
            .scene
            .dialog
            .as_ref()
            .map_or(&self.scene.body, |d| &d.body);
        walk(body, true, &mut out);
        out
    }

    pub fn accessibility(&self) -> Vec<Accessible<'_>> {
        let mut items = vec![];
        if let Some(dialog) = &self.scene.dialog {
            items.push(Accessible {
                id: dialog.id,
                name: &dialog.title,
                role: Role::Dialog,
                disabled: false,
                expanded: None,
                focused: false,
                value: None,
            });
        }
        for (c, enabled) in self.visible() {
            let focused = self.focus == Some(c.id);
            items.push(Accessible {
                id: c.id,
                name: &c.label,
                role: c.kind.role(),
                disabled: !enabled,
                focused,
                expanded: match c.kind {
                    Kind::Section { expanded, .. } => Some(expanded),
                    Kind::Dropdown { .. } => Some(focused && self.search.is_some()),
                    _ => None,
                },
                value: match &c.kind {
                    Kind::TextInput { value, .. } | Kind::Row(value) | Kind::Empty(value) => {
                        Some(value.clone())
                    }
                    Kind::Dropdown { choices, selected } => {
                        selected.and_then(|i| choices.get(i).cloned())
                    }
                    Kind::Playback {
                        position_ms,
                        duration_ms,
                        playing,
                    } => Some(format!(
                        "{} / {} ms ({})",
                        position_ms,
                        duration_ms,
                        if *playing { "playing" } else { "paused" }
                    )),
                    _ => None,
                },
            });
        }
        items
    }

    pub(crate) fn target(&self) -> Option<&Kind> {
        let id = self.focus?;
        self.visible()
            .into_iter()
            .find(|(c, enabled)| *enabled && c.id == id && c.kind.interactive())
            .map(|(c, _)| &c.kind)
    }
    fn tab_stops(&self) -> Vec<Id> {
        self.visible()
            .into_iter()
            .filter(|(c, enabled)| *enabled && c.kind.interactive())
            .map(|(c, _)| c.id)
            .collect()
    }
    fn advance(&mut self, reverse: bool) {
        self.search = None;
        let ids = self.tab_stops();
        if ids.is_empty() {
            self.focus = None;
            return;
        }
        let len = ids.len();
        let index = match ids.iter().position(|&id| Some(id) == self.focus) {
            None if reverse => len - 1,
            None => 0,
            Some(i) if reverse => (i + len - 1) % len,
            Some(i) => (i + 1) % len,
        };
        self.focus = Some(ids[index]);
    }

    pub fn options(&self) -> Vec<(usize, &str)> {
        let (Some(search), Some(Kind::Dropdown { choices, .. })) = (&self.search, self.target())
        else {
            return vec![];
        };
        let query = search.query.to_lowercase();
        choices
            .iter()
            .enumerate()
            .filter(|(_, s)| s.to_lowercase().contains(&query))
            .map(|(i, s)| (i, s.as_str()))
            .collect()
    }

    pub(crate) fn search(&self, id: Id) -> Option<(&str, usize)> {
        if self.focus != Some(id) {
            return None;
        }
        self.search.as_ref().map(|s| (s.query.as_str(), s.active))
    }

    pub fn input(&mut self, input: Input) -> Option<Intent> {
        match input {
            Input::Key(key) => self.key(key),
            Input::Choose(id, index) => {
                if self.focus == Some(id) && self.options().iter().any(|(i, _)| *i == index) {
                    self.search = None;
                    return Some(Intent::Select(id, index));
                }
                None
            }
            Input::Press(id) | Input::Edit(id, _) => {
                if !self.tab_stops().contains(&id) {
                    return None;
                }
                if self.focus != Some(id) {
                    self.focus = Some(id);
                    self.search = None;
                }
                match input {
                    Input::Edit(_, value) => match self.target()? {
                        Kind::TextInput { .. } => Some(Intent::Edit(id, value)),
                        Kind::Dropdown { .. } => {
                            self.search = Some(Search {
                                query: value,
                                active: 0,
                            });
                            None
                        }
                        _ => None,
                    },
                    _ => match self.target()? {
                        Kind::Dropdown { .. } => {
                            self.search.get_or_insert(Search {
                                query: String::new(),
                                active: 0,
                            });
                            None
                        }
                        Kind::TextInput { .. } => None,
                        Kind::Toast(_) => Some(Intent::Dismiss(id)),
                        _ => Some(Intent::Activate(id)),
                    },
                }
            }
        }
    }

    fn key(&mut self, key: Key) -> Option<Intent> {
        if matches!(key, Key::Tab | Key::BackTab) {
            self.advance(key == Key::BackTab);
            return None;
        }
        if key == Key::Escape {
            if self.search.take().is_some() {
                return None;
            }
            return self.scene.dialog.as_ref().map(|d| Intent::Dismiss(d.id));
        }
        let id = self.focus?;
        match (self.target()?, key) {
            (Kind::Dropdown { .. }, Key::Down | Key::Up | Key::Enter) => {
                if self.search.is_none() {
                    return self.input(Input::Press(id));
                }
                let n = self.options().len();
                if n == 0 {
                    return None;
                }
                let active = &mut self.search.as_mut()?.active;
                match key {
                    Key::Up => *active = (*active + n - 1) % n,
                    Key::Down => *active = (*active + 1) % n,
                    _ => {
                        let row = *active;
                        let index = self.options()[row].0;
                        return self.input(Input::Choose(id, index));
                    }
                }
                None
            }
            (
                Kind::Playback {
                    position_ms,
                    duration_ms,
                    ..
                },
                Key::Left | Key::Right,
            ) => {
                let ms = if key == Key::Left {
                    position_ms.saturating_sub(5000)
                } else {
                    position_ms.saturating_add(5000)
                };
                Some(Intent::Seek(id, ms.min(*duration_ms)))
            }
            (kind, Key::Space | Key::Enter) if !kind.editable() => self.input(Input::Press(id)),
            _ => None,
        }
    }
}
