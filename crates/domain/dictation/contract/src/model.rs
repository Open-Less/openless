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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Shift(Side),
    Control(Side),
    Alt(Side),
    Meta(Side),
    Escape,
    Named(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    Hold,
    Toggle,
    DoubleTap,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub chord: Vec<Key>,
    pub gesture: Gesture,
}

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

pub enum DictationCommand {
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
