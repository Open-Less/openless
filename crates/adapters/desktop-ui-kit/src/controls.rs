extern crate openless_facade;
use crate::std::prelude::rust_2024::*;
use crate::{Axis, Layout, TextStyle};
use crate::{
    Scale, Theme,
    std::{format, vec},
};
use openless_facade::assist::Change;

pub type Id = u64;

/// IDs are stable across revisions and unique within a window, including its dialog.
#[derive(Clone, Default)]
pub struct AccessibilityLabels {
    pub enabled: String,
    pub disabled: String,
    pub playing: String,
    pub paused: String,
}
#[derive(Clone)]
pub struct Scene {
    pub accessibility_labels: AccessibilityLabels,
    pub typography: openless_facade::lifecycle::Typography,
    pub body: Vec<Control>,
    pub dialog: Option<Dialog>,
    pub dialog_style: DialogStyle,
    pub theme: Theme,
    pub scale: Scale,
    pub reduce_motion: bool,
    pub motion: crate::MotionProfile,
    /// Requested once when presenting a new editor or search field.
    pub focus: Option<Id>,
    /// Search field of a list with type-to-filter and playback navigation.
    /// The view owns selection and playback, the kit owns focus and IME.
    pub record_list: Option<Id>,
    /// Scroll a row into view without moving keyboard or text focus.
    pub reveal: Option<Id>,
    /// Only commands enabled by the current view or dialog are routed.
    pub shortcuts: Vec<Shortcut>,
}
impl Scene {
    pub fn new(body: Vec<Control>) -> Self {
        Self {
            accessibility_labels: AccessibilityLabels::default(),
            typography: Default::default(),
            body,
            dialog: None,
            dialog_style: DialogStyle::Centered,
            theme: Theme::Light,
            scale: Scale::default(),
            reduce_motion: false,
            motion: Default::default(),
            focus: None,
            record_list: None,
            reveal: None,
            shortcuts: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub enum DialogStyle {
    #[default]
    Centered,
    Confirm,
    Sheet {
        width: f32,
        height: f32,
    },
    Form {
        width: f32,
    },
    Preview {
        width: f32,
        max_height: f32,
    },
    Drawer {
        width: f32,
    },
    Pane,
    Popover {
        anchor: Id,
        width: f32,
    },
    Video,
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
    pub tooltip: Option<String>,
    pub enabled: bool,
    pub layout: Layout,
}
impl Control {
    pub(crate) fn children(&self) -> &[Control] {
        if self.layout.disclosure.is_some_and(|d| !d.expanded) {
            &[]
        } else {
            self.kind.children()
        }
    }
    pub fn new(id: Id, label: impl Into<String>, kind: Kind) -> Self {
        Self {
            id,
            label: label.into(),
            kind,
            tooltip: None,
            enabled: true,
            layout: Layout::default(),
        }
    }
    pub fn layout(mut self, layout: Layout) -> Self {
        self.layout = layout;
        self
    }
    pub fn tooltip(mut self, value: impl Into<String>) -> Self {
        self.tooltip = Some(value.into());
        self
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
pub struct Column {
    /// The share of the maximum across the visible dates.
    pub fraction: f32,
    pub caption: String,
    pub axis: String,
    pub hint: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Illustration {
    HistoryList,
    HistoryDetail,
    VocabGrid,
    LocalModels,
    LockedPacks,
    NoResults,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TutorialClip {
    Shortcut,
    Advanced,
    Materials,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaState {
    Progress { position_ms: u64, duration_ms: u64 },
    Failed,
}

#[derive(Clone)]
pub enum Kind {
    MotionCurve(crate::MotionKind),
    Progress(f32),
    Tutorial {
        clip: TutorialClip,
        paused: bool,
        /// Changing the command identity requests one seek or retry.
        seek: Option<(u64, u64)>,
    },
    Timeline {
        position_ms: u64,
        duration_ms: u64,
    },
    Illustration(Illustration),
    Segments(Vec<Control>),
    Segment {
        active: bool,
        compact: bool,
    },
    ColumnChart {
        columns: Vec<Column>,
        compact: bool,
    },
    UsageChart {
        columns: Vec<Column>,
        tight: bool,
    },
    Png(crate::std::sync::Arc<[u8]>),
    Slider {
        min: i32,
        max: i32,
        value: i32,
    },
    CalendarDay {
        group: Id,
        index: usize,
    },
    Group(Axis, Vec<Control>),
    /// One hit target and keyboard action for a card's passive contents.
    ActionGroup(Axis, Vec<Control>),
    Text(TextStyle),
    IconButton {
        icon: String,
        active: bool,
        icon_only: bool,
        variant: Button,
    },
    Toggle(bool),
    Checkbox(bool),
    Password {
        value: String,
        placeholder: String,
    },
    Multiline {
        value: String,
        placeholder: String,
        rows: usize,
    },
    Diff(Vec<Change>),
    DiffEditor {
        value: String,
        rows: usize,
        changes: Vec<Change>,
    },
    Meter(Vec<u16>),
    /// Display the newest visible text while keeping its full accessible label.
    TranscriptRail {
        font_size: f32,
    },
    Spinner,
    Sweep {
        progress: f32,
    },
    Bars(Vec<u16>),
    Image(String),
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
    Slider,
    CalendarDay,
    Group,
    Switch,
    Checkbox,
    Image,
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
    pub secure: bool,
    pub checked: Option<bool>,
    pub disabled: bool,
    pub expanded: Option<bool>,
    pub focused: bool,
    pub value: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Home,
    End,
    Search,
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

/// Platform command-key equivalents. The view owns their destinations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    Find,
    MotionTuning,
    Gallery,
    Save,
    CommandEnter,
    Navigate(u8),
    Usage,
    New,
}

pub enum Input {
    Shortcut(Shortcut),
    Hover(Id, bool),
    SeekFraction(Id, f32),
    Move(Id, Id),
    Key(Key),
    Press(Id),
    Edit(Id, String),
    Choose(Id, usize),
}

#[derive(PartialEq, Eq)]
pub enum Intent {
    Shortcut(Shortcut),
    Visibility(Id, bool),
    Media(Id, MediaState),
    Hover(Id, bool),
    Slide(Id, i32),
    Move(Id, Id),
    Search,
    ListKey { searching: bool, key: Key },
    Activate(Id),
    Dismiss(Id),
    Edit(Id, String),
    Select(Id, usize),
    Seek(Id, u64),
}

impl crate::std::fmt::Debug for Intent {
    fn fmt(&self, f: &mut crate::std::fmt::Formatter<'_>) -> crate::std::fmt::Result {
        match self {
            Self::Visibility(id, visible) => f
                .debug_tuple("Visibility")
                .field(id)
                .field(visible)
                .finish(),
            Self::Hover(id, entered) => f.debug_tuple("Hover").field(id).field(entered).finish(),
            Self::Media(id, state) => f.debug_tuple("Media").field(id).field(state).finish(),
            Self::Slide(id, value) => f.debug_tuple("Slide").field(id).field(value).finish(),
            Self::Search => f.write_str("Search"),
            Self::Shortcut(command) => f.debug_tuple("Shortcut").field(command).finish(),
            Self::ListKey { searching, key } => f
                .debug_struct("ListKey")
                .field("searching", searching)
                .field("key", key)
                .finish(),
            Self::Move(id, target) => f.debug_tuple("Move").field(id).field(target).finish(),
            Self::Activate(id) => f.debug_tuple("Activate").field(id).finish(),
            Self::Dismiss(id) => f.debug_tuple("Dismiss").field(id).finish(),
            Self::Edit(id, _) => f.debug_tuple("Edit").field(id).field(&"[private]").finish(),
            Self::Select(id, index) => f.debug_tuple("Select").field(id).field(index).finish(),
            Self::Seek(id, ms) => f.debug_tuple("Seek").field(id).field(ms).finish(),
        }
    }
}

impl Kind {
    pub(crate) fn children(&self) -> &[Control] {
        match self {
            Self::Section {
                expanded: true,
                children,
            }
            | Self::Segments(children)
            | Self::Group(_, children)
            | Self::ActionGroup(_, children) => children,
            _ => &[],
        }
    }

    pub(crate) fn interactive(&self) -> bool {
        !matches!(
            self,
            Self::Group(..)
                | Self::Segments(..)
                | Self::MotionCurve(_)
                | Self::Progress(_)
                | Self::ColumnChart { .. }
                | Self::UsageChart { .. }
                | Self::Tutorial { .. }
                | Self::Png(_)
                | Self::Text(_)
                | Self::Diff(_)
                | Self::Bars(_)
                | Self::Meter(_)
                | Self::TranscriptRail { .. }
                | Self::Spinner
                | Self::Sweep { .. }
                | Self::Image(_)
                | Self::Illustration(_)
                | Self::Tag(_)
                | Self::Empty(_)
                | Self::Skeleton
        )
    }

    pub(crate) fn editable(&self) -> bool {
        matches!(
            self,
            Self::TextInput { .. }
                | Self::Password { .. }
                | Self::Multiline { .. }
                | Self::DiffEditor { .. }
                | Self::Dropdown { .. }
        )
    }

    fn role(&self) -> Role {
        match self {
            Self::Group(..) | Self::Segments(..) => Role::Group,
            Self::Tutorial { .. } => Role::Image,
            Self::Timeline { .. } => Role::Slider,
            Self::Segment { .. } => Role::Button,
            Self::ColumnChart { .. }
            | Self::UsageChart { .. }
            | Self::Png(_)
            | Self::MotionCurve(_) => Role::Image,
            Self::Slider { .. } => Role::Slider,
            Self::CalendarDay { .. } => Role::CalendarDay,
            Self::Text(_) | Self::Diff(_) => Role::Text,
            Self::Image(_) | Self::Illustration(_) | Self::Bars(_) => Role::Image,
            Self::Progress(_) | Self::Meter(_) | Self::Sweep { .. } | Self::Spinner => {
                Role::Progress
            }
            Self::TranscriptRail { .. } => Role::Text,
            Self::Toggle(_) => Role::Switch,
            Self::Checkbox(_) => Role::Checkbox,
            Self::Password { .. } | Self::Multiline { .. } | Self::DiffEditor { .. } => {
                Role::TextField
            }
            Self::ActionGroup(..) | Self::Button(_) | Self::IconButton { .. } | Self::Row(_) => {
                Role::Button
            }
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
    tab_focus: bool,
    search: Option<Search>,
    hovered: Option<Id>,
}

impl Interface {
    pub fn new(scene: Scene) -> Self {
        let mut ui = Self {
            scene: Scene::new(vec![]),
            focus: None,
            restore: None,
            tab_focus: false,
            search: None,
            hovered: None,
        };
        ui.update(scene);
        ui
    }
    pub fn update(&mut self, scene: Scene) {
        let old = self.scene.dialog.as_ref().map(|d| d.id);
        let new = scene.dialog.as_ref().map(|d| d.id);
        self.scene = scene;
        if old != new {
            self.hovered = None;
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
        if let Some(id) = self.scene.focus
            && self.tab_stops().contains(&id)
            && self.focus != Some(id)
        {
            self.focus = Some(id);
            self.search = None;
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
                walk(control.children(), enabled, out);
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
                secure: false,
                checked: None,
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
                role: if c.layout.expanded.is_some() {
                    Role::Disclosure
                } else {
                    c.kind.role()
                },
                secure: matches!(c.kind, Kind::Password { .. }),
                checked: match c.kind {
                    Kind::Toggle(v) | Kind::Checkbox(v) | Kind::Segment { active: v, .. } => {
                        Some(v)
                    }
                    _ => None,
                },
                disabled: !enabled,
                focused,
                expanded: match c.kind {
                    Kind::Section { expanded, .. } => Some(expanded),
                    Kind::Dropdown { .. } => Some(focused && self.search.is_some()),
                    _ => c.layout.expanded,
                },
                value: match &c.kind {
                    Kind::Toggle(on) | Kind::Checkbox(on) => Some(if *on {
                        self.scene.accessibility_labels.enabled.clone()
                    } else {
                        self.scene.accessibility_labels.disabled.clone()
                    }),
                    Kind::ColumnChart { columns, .. } | Kind::UsageChart { columns, .. } => Some(
                        columns
                            .iter()
                            .map(|point| point.hint.as_str())
                            .collect::<Vec<_>>()
                            .join("\n"),
                    ),
                    Kind::Progress(value) => Some(format!("{:.0}%", value.clamp(0., 1.) * 100.)),
                    Kind::MotionCurve(kind) => Some(self.scene.motion.caption(*kind)),
                    Kind::Slider { value, .. } => Some(value.to_string()),
                    Kind::Timeline {
                        position_ms,
                        duration_ms,
                    } => Some(format!("{position_ms} / {duration_ms} ms")),
                    Kind::Meter(samples) => samples.last().map(|v| v.to_string()),
                    Kind::TextInput { value, .. }
                    | Kind::Multiline { value, .. }
                    | Kind::DiffEditor { value, .. }
                    | Kind::Row(value)
                    | Kind::Empty(value) => Some(value.clone()),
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
                        if *playing {
                            &self.scene.accessibility_labels.playing
                        } else {
                            &self.scene.accessibility_labels.paused
                        }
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
    pub fn calendar_label(&self) -> Option<&str> {
        let target = self.hovered.or(self.focus)?;
        self.visible().into_iter().find_map(|(item, enabled)| {
            (enabled && item.id == target && matches!(item.kind, Kind::CalendarDay { .. }))
                .then_some(item.label.as_str())
        })
    }
    pub(crate) fn calendar_active(&self, id: Id) -> bool {
        self.hovered.or(self.focus) == Some(id)
    }
    /// Scroll each ancestor to its own direct child. The renderer attaches the
    /// same logical handles when a newer scene replaces this one.
    pub fn focus_path(&self) -> Vec<(Id, usize)> {
        self.path_to(self.focus)
    }

    pub(crate) fn reveal_target(&self) -> Option<Id> {
        if self.scene.dialog.is_none()
            && let Some(row) = self.scene.reveal
        {
            return Some(row);
        }
        self.focus
    }

    pub fn reveal_path(&self) -> Vec<(Id, usize)> {
        self.path_to(self.reveal_target())
    }

    fn path_to(&self, target: Option<Id>) -> Vec<(Id, usize)> {
        fn find(nodes: &[Control], focus: Id, out: &mut Vec<(Id, usize)>) -> Option<usize> {
            for (index, item) in nodes.iter().enumerate() {
                if item.id == focus {
                    return Some(index);
                }
                if let Some(child) = find(item.children(), focus, out) {
                    if item.layout.scroll {
                        out.push((item.id, child));
                    }
                    return Some(index);
                }
            }
            None
        }
        let mut path = vec![];
        if let Some(id) = target {
            find(
                self.scene
                    .dialog
                    .as_ref()
                    .map_or(&self.scene.body, |d| &d.body),
                id,
                &mut path,
            );
        }
        path
    }
    fn advance(&mut self, reverse: bool) {
        self.search = None;
        self.hovered = None;
        let active_group = match self.target() {
            Some(Kind::CalendarDay { group, .. }) => Some(*group),
            _ => None,
        };
        let mut groups = crate::std::collections::HashSet::new();
        let ids: Vec<_> = self
            .visible()
            .into_iter()
            .filter_map(|(c, enabled)| {
                if !enabled || !c.kind.interactive() {
                    return None;
                }
                if let Kind::CalendarDay { group, .. } = c.kind {
                    if Some(group) == active_group {
                        return (Some(c.id) == self.focus).then_some(c.id);
                    }
                    if !groups.insert(group) {
                        return None;
                    }
                }
                Some(c.id)
            })
            .collect();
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

    fn siblings(&self, source: Id) -> Option<Vec<Id>> {
        let visible = self.visible();
        let (row, _) = visible
            .iter()
            .find(|(c, enabled)| *enabled && c.id == source)?;
        let group = row.layout.reorder?;
        Some(
            visible
                .iter()
                .filter_map(|(c, enabled)| {
                    (*enabled && c.layout.reorder == Some(group)).then_some(c.id)
                })
                .collect(),
        )
    }

    pub fn input(&mut self, input: Input) -> Option<Intent> {
        match input {
            Input::Key(key) => self.key(key),
            Input::Shortcut(command) => {
                if self.search.is_some() || !self.scene.shortcuts.contains(&command) {
                    return None;
                }
                if self.scene.dialog.is_some()
                    && !matches!(
                        command,
                        Shortcut::Save | Shortcut::CommandEnter | Shortcut::Gallery
                    )
                {
                    return None;
                }
                Some(Intent::Shortcut(command))
            }
            Input::Hover(id, over) => {
                if self
                    .visible()
                    .iter()
                    .any(|(c, active)| *active && c.id == id && c.layout.hover_input)
                {
                    return Some(Intent::Hover(id, over));
                }
                if over
                    && self.visible().iter().any(|(c, e)| {
                        *e && c.id == id && matches!(c.kind, Kind::CalendarDay { .. })
                    })
                {
                    self.hovered = Some(id);
                } else if self.hovered == Some(id) {
                    self.hovered = None;
                }
                None
            }
            Input::SeekFraction(id, fraction) => {
                if !fraction.is_finite() {
                    return None;
                }
                let pos = fraction.clamp(0., 1.) as f64;
                let intent = self
                    .visible()
                    .into_iter()
                    .find(|(c, e)| *e && c.id == id)
                    .and_then(|(c, _)| match c.kind {
                        Kind::Playback { duration_ms, .. } | Kind::Timeline { duration_ms, .. } => {
                            Some(Intent::Seek(id, (pos * duration_ms as f64).round() as u64))
                        }
                        Kind::Slider { min, max, .. } if min <= max => Some(Intent::Slide(
                            id,
                            (min as f64 + pos * (max as f64 - min as f64)).round() as i32,
                        )),
                        _ => None,
                    })?;
                self.focus = Some(id);
                self.search = None;
                Some(intent)
            }
            Input::Move(from, to) => {
                if from == to || !self.siblings(from)?.contains(&to) {
                    return None;
                }
                self.focus = Some(from);
                self.search = None;
                Some(Intent::Move(from, to))
            }
            Input::Choose(id, index) => {
                if self.focus == Some(id) && self.options().iter().any(|(i, _)| *i == index) {
                    self.search = None;
                    return Some(Intent::Select(id, index));
                }
                None
            }
            Input::Press(id) | Input::Edit(id, _) => {
                self.tab_focus = false;
                if !self.tab_stops().contains(&id) {
                    return None;
                }
                if self.focus != Some(id) {
                    self.focus = Some(id);
                    self.search = None;
                }
                match input {
                    Input::Edit(_, value) => match self.target()? {
                        Kind::TextInput { .. }
                        | Kind::Multiline { .. }
                        | Kind::DiffEditor { .. }
                        | Kind::Password { .. } => Some(Intent::Edit(id, value)),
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
                        Kind::TextInput { .. }
                        | Kind::Multiline { .. }
                        | Kind::DiffEditor { .. }
                        | Kind::Password { .. } => None,
                        Kind::CalendarDay { .. } | Kind::Slider { .. } | Kind::Timeline { .. } => {
                            None
                        }
                        Kind::Toast(_) => Some(Intent::Dismiss(id)),
                        _ => Some(Intent::Activate(id)),
                    },
                }
            }
        }
    }

    fn list_key(&mut self, key: Key) -> Option<Intent> {
        let search = self.scene.record_list?;
        if self.scene.dialog.is_some() || self.search.is_some() {
            return None;
        }
        let searching = self.focus == Some(search);
        if searching {
            match key {
                Key::Enter | Key::Escape => self.focus = None,
                Key::Up | Key::Down => {}
                _ => return None,
            }
        } else {
            let control = self.target();
            if control.is_some_and(Kind::editable)
                || matches!(
                    control,
                    Some(Kind::Slider { .. } | Kind::Segment { .. } | Kind::Timeline { .. })
                )
                || (self.tab_focus
                    && self.focus.is_some()
                    && matches!(key, Key::Space | Key::Enter))
                || !matches!(
                    key,
                    Key::Up
                        | Key::Down
                        | Key::Enter
                        | Key::Space
                        | Key::Left
                        | Key::Right
                        | Key::Escape
                )
            {
                return None;
            }
        }
        self.tab_focus = false;
        Some(Intent::ListKey { searching, key })
    }

    fn key(&mut self, key: Key) -> Option<Intent> {
        if key == Key::Search {
            return (self.scene.dialog.is_none() && self.search.is_none())
                .then_some(Intent::Search);
        }
        if matches!(key, Key::Tab | Key::BackTab) {
            self.advance(key == Key::BackTab);
            self.tab_focus = true;
            return None;
        }
        if let Some(intent) = self.list_key(key) {
            return Some(intent);
        }
        if key == Key::Escape {
            if self.search.take().is_some() {
                return None;
            }
            return Some(Intent::Dismiss(
                self.scene.dialog.as_ref().map_or(0, |d| d.id),
            ));
        }
        let id = self.focus?;
        match (self.target()?, key) {
            (Kind::Segment { .. }, Key::Left | Key::Right | Key::Home | Key::End) => {
                let ids = self.visible().into_iter().find_map(|(c, enabled)| {
                    let Kind::Segments(items) = &c.kind else {
                        return None;
                    };
                    (enabled && items.iter().any(|item| item.id == id)).then(|| {
                        items
                            .iter()
                            .filter(|item| item.enabled)
                            .map(|item| item.id)
                            .collect::<Vec<_>>()
                    })
                })?;
                let current = ids.iter().position(|&item| item == id)?;
                let next = match key {
                    Key::Left => current.checked_sub(1)?,
                    Key::Right => current + 1,
                    Key::Home => 0,
                    Key::End => ids.len().checked_sub(1)?,
                    _ => return None,
                };
                if current == next {
                    return None;
                }
                self.input(Input::Press(*ids.get(next)?))
            }
            (
                Kind::CalendarDay { group, index },
                Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End,
            ) => {
                let target = match key {
                    Key::Left => index.saturating_sub(7),
                    Key::Right => index.saturating_add(7),
                    Key::Up => index.saturating_sub(1),
                    Key::Down => index.saturating_add(1),
                    Key::Home => 0,
                    Key::End => usize::MAX,
                    _ => return None,
                };
                let next = self
                    .visible()
                    .into_iter()
                    .filter_map(|(c, e)| match c.kind {
                        Kind::CalendarDay { group: g, index } if e && g == *group => {
                            Some((index.abs_diff(target), c.id))
                        }
                        _ => None,
                    })
                    .min()?
                    .1;
                self.hovered = None;
                self.focus = Some(next);
                None
            }
            (
                Kind::Slider { min, max, value },
                Key::Left | Key::Right | Key::Down | Key::Up | Key::Home | Key::End,
            ) if min <= max => {
                let update = match key {
                    Key::Left | Key::Down => value.saturating_sub(1),
                    Key::Up | Key::Right => value.saturating_add(1),
                    Key::Home => *min,
                    Key::End => *max,
                    _ => return None,
                };
                Some(Intent::Slide(id, update.clamp(*min, *max)))
            }
            (Kind::ActionGroup(..), Key::Up | Key::Down) => {
                let ids = self.siblings(id)?;
                let row = ids.iter().position(|&v| v == id)?;
                let target = if key == Key::Up {
                    row.checked_sub(1)?
                } else {
                    row + 1
                };
                Some(Intent::Move(id, *ids.get(target)?))
            }
            (Kind::TextInput { .. } | Kind::Password { .. }, Key::Enter) => {
                Some(Intent::Activate(id))
            }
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
                }
                | Kind::Timeline {
                    position_ms,
                    duration_ms,
                },
                Key::Left | Key::Right | Key::Up | Key::Down,
            ) => {
                let ms = if matches!(key, Key::Left | Key::Down) {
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
