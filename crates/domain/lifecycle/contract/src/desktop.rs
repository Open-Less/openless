use crate::PlatformError;
pub use openless_dictation_contract::{DisplayTarget, HostEffect};
use openless_values::BoxFuture;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Diagnostic {
    Startup,
    Cursor,
    Hotwords,
    Network,
    RetryHotkeys,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiagnosticResult {
    Startup {
        core_ms: u64,
        storage_ms: u64,
        window_ms: u64,
        first_frame_ms: u64,
    },
    Cursor {
        application: String,
        selected_chars: u64,
        writable: bool,
    },
    Hotwords(Vec<String>),
    Network {
        elapsed_ms: u64,
    },
    HotkeysReady,
}

pub trait Diagnostics: Send + Sync {
    fn diagnose(&self, query: Diagnostic)
    -> BoxFuture<'_, Result<DiagnosticResult, PlatformError>>;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FontFamily {
    #[default]
    System,
    Humanist,
    Cjk,
    Serif,
    Song,
    Mono,
    Menlo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fonts {
    pub ui: FontFamily,
    pub title: FontFamily,
    pub body: FontFamily,
    pub numbers: FontFamily,
    pub code: FontFamily,
}

impl Default for Fonts {
    fn default() -> Self {
        Self {
            ui: FontFamily::System,
            title: FontFamily::System,
            body: FontFamily::System,
            numbers: FontFamily::System,
            code: FontFamily::Mono,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReadingWidth {
    Narrow,
    #[default]
    Comfortable,
    Wide,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScrollbarVisibility {
    #[default]
    System,
    WhenScrolling,
    Always,
    Hidden,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Typography {
    pub fonts: Fonts,
    pub width: ReadingWidth,
    pub scrollbar_visibility: ScrollbarVisibility,
    /// Styles and tools, in sidebar order.
    pub sidebar_groups: [bool; 2],
}
