//! Local target evidence shared by host integrations.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostTargetIdentity {
    pub process_id: u32,
    /// Opaque, process-local token; not a native handle or a window title.
    pub window_token: String,
    /// Opaque token for the actual focused input control, not merely its app.
    pub control_token: String,
    pub selection: Option<HostSelectionRange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostSelectionRange {
    pub start: u64,
    pub length: u64,
    /// Selection offsets in native HostTextUnit coordinates.
    pub unit: HostTextUnit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostTextUnit {
    Utf16,
    Native,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostTargetValidation {
    Current,
    Unavailable,
    TargetChanged,
    PositionChanged,
    Cancelled,
}
