use openless_values::{LanguageTag, MonotonicTick, OperationId, SequenceNo, SessionId, StyleId};

/// Opaque identity of a focused document, caret and selection at capture time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetReceipt(pub u64);

/// Identifies a confirmed edit and the adapter-held information required to undo it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditReceipt(pub u64);

pub struct SelectionSnapshot {
    pub target: TargetReceipt,
    pub text: String,
}

pub struct EditObservation {
    pub edit: EditReceipt,
    pub current_text: String,
    pub observed_at: MonotonicTick,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryOutcome {
    Applied(EditReceipt),
    DefinitelyUnapplied,
    TargetChanged,
    /// Side effects may have occurred. Never repeat or fall back automatically.
    OutcomeUnknown,
}

pub struct ForegroundScene {
    pub application: String,
    pub browser_domain: Option<String>,
    pub terminal: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostError {
    PermissionDenied,
    Unavailable,
    Unsupported,
    StaleReceipt,
    ShortcutConflict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioError {
    PermissionDenied,
    DeviceLost,
    UnsupportedFormat,
    Interrupted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Key {
    Shift(Side),
    Control(Side),
    Alt(Side),
    Meta(Side),
    Escape,
    /// Internal interception event, never a physical shortcut binding.
    #[serde(skip)]
    FinishRecording,
    Named(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Gesture {
    Hold,
    Toggle,
    DoubleTap,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Shortcut {
    pub chord: Vec<Key>,
    pub gesture: Gesture,
}

impl Shortcut {
    /// Unsided modifier bindings accept either physical side. Explicit sides
    /// stay distinct in the raw stream, including simultaneous modifier presses.
    pub fn accepts(&self, physical: &Key) -> bool {
        self.chord.iter().any(|key| key.matches_physical(physical))
    }
}

impl Key {
    pub fn matches_physical(&self, physical: &Key) -> bool {
        let Self::Named(name) = self else {
            return self == physical;
        };
        let names: &[&str] = match physical {
            Self::Control(_) => &["ctrl", "control"],
            Self::Shift(_) => &["shift"],
            Self::Alt(_) => &["alt", "option", "opt"],
            Self::Meta(_) => &["cmd", "command", "meta", "super", "win"],
            Self::Named(value) => return name.eq_ignore_ascii_case(value),
            Self::Escape | Self::FinishRecording => return false,
        };
        names.iter().any(|alias| name.eq_ignore_ascii_case(alias))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    pub key: Key,
    pub pressed: bool,
    pub at: MonotonicTick,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StyleTarget {
    Automatic,
    SkipAutomatic,
    Selected(StyleId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DictationTarget {
    pub style: StyleTarget,
    pub translate_to: Option<LanguageTag>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activation {
    Manual,
    Shortcut(Gesture),
    Voice,
    Remote,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Microphone {
    /// System default at enumeration time, independent of the user's override.
    pub is_default: bool,
    /// Stable device identity, independent of its display name.
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Script {
    #[default]
    Preserve,
    Simplified,
    Traditional,
}

pub enum DictationCommand {
    SetStandby(bool),
    /// Produces levels until cancelled. Never records or delivers text.
    MonitorMicrophone,
    StartNote,
    SetShortcut(Shortcut),
    SetVoiceActivation(bool),
    Start {
        activation: Activation,
        target: DictationTarget,
    },
    Retarget {
        session: SessionId,
        target: DictationTarget,
    },
    Stop(SessionId),
    Cancel(SessionId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DictationState {
    Idle,
    Listening {
        session: SessionId,
        target: DictationTarget,
        level_per_mille: u16,
    },
    Processing {
        session: SessionId,
        target: DictationTarget,
    },
    Delivering {
        session: SessionId,
        operation: OperationId,
    },
    DeliveryFinished {
        session: SessionId,
        result: DeliveryOutcome,
    },
    CopiedToClipboard(SessionId),
}

/// Each revision supersedes the previous hypothesis for the same segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranscriptUpdate {
    pub session: SessionId,
    pub segment: SequenceNo,
    pub text: String,
    pub is_final: bool,
}

/// Device-local listening health, independent of a recording session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StandbyState {
    #[default]
    Disabled,
    Paused,
    Starting,
    Listening,
    Prewarmed,
    MissingModel,
    Failed,
}
