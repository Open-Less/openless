//! Native capabilities stay in the host. Resource lookups never receive private inputs.
use openless_desktop_ui_kit::{Id, Scene, Theme};
use openless_facade::{
    LanguageTag, LocationId, MonotonicTick, WallTimestamp, dictation::Key, history::TimeRange,
    knowledge::ApplicationId,
};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    MacOS,
    Windows,
    Linux,
}
pub enum DateFormat {
    Month,
    Weekday,
    DayOfMonth,
    Day,
    Time,
    DateTime,
}
/// Local civil calendar information is supplied by the host alongside DST-aware days.
pub struct CalendarYear {
    pub title: String,
    pub first_day: WallTimestamp,
    pub first_weekday: usize,
    pub months: [String; 12],
    pub day_count: usize,
}
pub trait Resources {
    fn noise_filter_available(
        &self,
        _algorithm: openless_facade::dictation::NoiseAlgorithm,
    ) -> bool {
        true
    }
    /// Logical work area available at the suggestion anchor and OS text scale.
    fn suggestion_space(&self) -> Option<([f32; 2], f32)> {
        None
    }
    /// True only when the macOS host exposes app-scoped controls.
    fn scoped_app_access(&self) -> bool {
        false
    }
    /// The launch profile supplies OS-specific defaults for reset actions.
    fn default_shortcut(
        &self,
        _action: openless_facade::lifecycle::HotkeyAction,
    ) -> Option<openless_facade::dictation::Shortcut> {
        None
    }
    /// Interface catalogs differ from the translation provider's language list.
    fn interface_languages(&self) -> Option<Vec<(LanguageTag, String)>> {
        None
    }
    /// Native display path associated with an approved directory handle.
    fn location_label(&self, _id: LocationId) -> Option<String> {
        None
    }
    fn application_icon(&self, _name: &str) -> Option<Arc<[u8]>> {
        None
    }
    fn calendar_year(&self, _now: WallTimestamp) -> Option<CalendarYear> {
        None
    }
    fn month_day(&self, when: WallTimestamp) -> String {
        self.timestamp(when, DateFormat::Day)
    }
    fn image_index(&self, number: usize) -> String {
        number.to_string()
    }
    fn decimal(&self, value: f64) -> String {
        format!("{value:.1}")
    }
    /// Look up a localized category label in the installed application catalog.
    fn category_name(&self, _id: &str) -> Option<String> {
        None
    }
    fn message(&self, key: &str, args: &[(&str, String)]) -> String;
    fn timestamp(&self, value: WallTimestamp, format: DateFormat) -> String;
}
pub struct Environment {
    pub resources: Arc<dyn Resources>,
    pub now: WallTimestamp,
    pub uptime: MonotonicTick,
    /// Oldest first, ending with today. Local calendar boundaries are supplied by the host.
    pub days: Vec<TimeRange>,
    pub languages: Vec<(LanguageTag, String)>,
    pub applications: Vec<(ApplicationId, String)>,
    pub platform: Platform,
    pub system_theme: Theme,
    pub reduce_motion: bool,
    /// Client area in logical points, excluding native chrome.
    pub width: f32,
    pub height: f32,
    pub version: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Surface {
    Main,
    Capsule,
    Preview,
    Assistant,
    Tray,
    Suggestions,
}
pub struct Overlay {
    pub scene: Scene,
    pub size: [f32; 2],
    pub input_regions: Vec<[f32; 4]>,
    pub focusable: bool,
}
pub struct MenuItem {
    pub id: Id,
    pub label: String,
    pub checked: bool,
    pub enabled: bool,
    pub children: Vec<MenuItem>,
}
pub struct Presentation {
    pub main: Scene,
    pub capsule: Option<Overlay>,
    pub display_target: openless_facade::lifecycle::DisplayTarget,
    pub preview: Option<Overlay>,
    pub assistant: Option<Overlay>,
    pub tray: Vec<MenuItem>,
    pub suggestions: Option<Overlay>,
    pub suggestion_position: openless_facade::lifecycle::SuggestionPosition,
}
impl Presentation {
    pub fn scene(&self, surface: Surface) -> Option<&Scene> {
        match surface {
            Surface::Main => Some(&self.main),
            Surface::Capsule => self.capsule.as_ref().map(|v| &v.scene),
            Surface::Preview => self.preview.as_ref().map(|v| &v.scene),
            Surface::Assistant => self.assistant.as_ref().map(|v| &v.scene),
            Surface::Tray => None,
            Surface::Suggestions => self.suggestions.as_ref().map(|v| &v.scene),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Picker {
    ModelDirectory,
    Workspace,
    Attachment(openless_facade::Generation),
    StyleArchive,
    StyleIcon {
        style: openless_facade::StyleId,
        revision: openless_facade::Revision,
    },
    Vocabulary,
    NoteDirectory,
}
pub enum Export {
    Style,
    Recording,
    NoteRecording { directory: Option<LocationId> },
}
pub enum Link {
    Documentation,
    Source,
    Feedback,
    Releases,
    Website,
    Credits,
    Service(String),
    KeyConsole(String),
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lesson {
    Shortcut,
    Advanced,
    Materials,
}
/// Effects are consumed once. A file picker returns opaque location handles or imported bytes.
pub enum Effect {
    Copy(String),
    CopyOriginals {
        request: openless_facade::RequestId,
        text: String,
    },
    OpenUrl(String),
    OpenLink(Link),
    Pick(Picker),
    Save(Export, Vec<u8>),
    Reveal(LocationId),
    CaptureShortcut,
    CancelCapture,
    PlayTutorial {
        lesson: Lesson,
        position_ms: u64,
    },
    StopTutorial,
    ShowMain,
    HideMain,
    Notify {
        title: String,
        message: String,
    },
    SetLocale(LanguageTag),
    ExportDiagnostics,
    AudioCue,
    SetNoteDirectory(Option<LocationId>),
    ClearApplicationHistory,
    Quit,
}
pub enum HostEvent {
    QuitRequested,
    Viewport {
        width: f32,
        height: f32,
    },
    Appearance {
        theme: Theme,
        reduce_motion: bool,
    },
    Tick {
        now: WallTimestamp,
        uptime: MonotonicTick,
    },
    Calendar(Vec<TimeRange>),
    Applications(Vec<(ApplicationId, String)>),
    Resources(Arc<dyn Resources>),
    Chord(Vec<Key>),
    Picked {
        purpose: Picker,
        location: LocationId,
        label: String,
    },
    Archive(Vec<u8>),
    /// The host converts a validated SVG selection with kit::style_icon_png.
    StyleIcon {
        style: openless_facade::StyleId,
        revision: openless_facade::Revision,
        png: Vec<u8>,
    },
    Vocabulary(String),
    NoteDirectory(Option<(LocationId, String)>),
    CopyResult(bool),
    CopiedOriginals {
        request: openless_facade::RequestId,
        success: bool,
    },
    Reactivated,
    MainHidden,
    Failed,
    Close(Surface),
}
