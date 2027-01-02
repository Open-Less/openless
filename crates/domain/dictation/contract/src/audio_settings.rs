use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DspStage {
    #[serde(alias = "acousticEchoCancellation")]
    Echo,
    #[serde(alias = "noiseReduction")]
    Noise,
    Dereverb,
    Equalizer,
    #[serde(alias = "amplifier")]
    Gain,
    Agc,
    Vad,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AecMode {
    #[default]
    Off,
    Light,
    Model,
}
/// Band gains supplied by the official equalizer catalog.
pub const EQUALIZER_PRESETS: &[(&str, [i8; 10])] = &[
    ("normal", [0; 10]),
    ("brightVocal", [-2, -1, 0, 1, 2, 3, 4, 4, 3, 2]),
    ("deepVoice", [3, 4, 4, 3, 1, 0, -1, -2, -2, -1]),
    ("podcast", [2, 3, 2, 0, -1, -1, 1, 2, 3, 2]),
    ("vocalClarity", [-1, -1, 0, 1, 2, 3, 4, 3, 2, 1]),
    ("warmVocal", [1, 2, 3, 2, 1, 0, -1, -1, 0, 1]),
];
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NoiseAlgorithm {
    #[default]
    Off,
    Spectral,
    Rnnoise,
    Purevox,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DspSettings {
    #[serde(alias = "processingOrder")]
    pub order: Vec<DspStage>,
    pub aec_mode: AecMode,
    pub agc_target: u8,
    pub agc_attack: u8,
    pub agc_decay: u8,
    pub dereverb_level: u8,
    pub equalizer_preamp_db: i8,
    pub noise_reduction: NoiseAlgorithm,
    pub noise_strength: u8,
    pub gain_db: i16,
    pub agc_enabled: bool,
    pub vad_enabled: bool,
    pub vad_threshold_db: i16,
    pub equalizer_enabled: bool,
    #[serde(alias = "equalizerBandsDb")]
    pub bands_db: [i8; 10],
}
impl Default for DspSettings {
    fn default() -> Self {
        Self {
            aec_mode: AecMode::Off,
            agc_target: 35,
            agc_attack: 50,
            agc_decay: 50,
            dereverb_level: 0,
            equalizer_preamp_db: 0,
            order: vec![
                DspStage::Echo,
                DspStage::Noise,
                DspStage::Dereverb,
                DspStage::Equalizer,
                DspStage::Gain,
                DspStage::Agc,
                DspStage::Vad,
            ],
            noise_reduction: NoiseAlgorithm::Off,
            noise_strength: 80,
            gain_db: 0,
            agc_enabled: false,
            vad_enabled: false,
            vad_threshold_db: -45,
            equalizer_enabled: false,
            bands_db: [0; 10],
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InsertionMode {
    #[default]
    Automatic,
    Tsf,
    SendInput,
    Paste,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NewlineMode {
    #[default]
    Auto,
    Enter,
    ShiftEnter,
    LineFeed,
    CrLf,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PasteShortcut {
    #[default]
    System,
    ControlV,
    ControlShiftV,
    ShiftInsert,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InsertionSettings {
    pub at_cursor: bool,
    pub mode: InsertionMode,
    pub newline: NewlineMode,
    pub restore_clipboard: bool,
    pub paste_shortcut: PasteShortcut,
    pub auto_enter: bool,
    pub auto_enter_delay_ms: u32,
    pub preview_selection: bool,
    pub cursor_context: bool,
}
impl Default for InsertionSettings {
    fn default() -> Self {
        Self {
            at_cursor: false,
            mode: InsertionMode::Automatic,
            newline: NewlineMode::Auto,
            restore_clipboard: true,
            paste_shortcut: PasteShortcut::System,
            auto_enter: false,
            auto_enter_delay_ms: 0,
            preview_selection: true,
            cursor_context: true,
        }
    }
}

use crate::{AudioError, EditReceipt};
use openless_values::{BoxFuture, SessionId};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DisplayTarget {
    #[default]
    CursorScreen,
    #[serde(alias = "primaryScreen")]
    MainScreen,
    ForegroundWindowScreen,
    AllScreens,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostEffect {
    BeginCapture {
        session: SessionId,
        mute: bool,
        cue: bool,
        display: DisplayTarget,
        insertion: InsertionSettings,
    },
    EndCapture {
        session: SessionId,
        cue: bool,
    },
    /// Host must re-check the exact live affirmative edit after any delay.
    AutoEnter {
        edit: EditReceipt,
        delay_ms: u32,
    },
}

pub trait CaptureEffects: Send + Sync {
    fn cancel_echo(
        &self,
        session: SessionId,
        reference: &[i16],
        pcm: &mut [i16],
    ) -> Result<(), AudioError>;
    /// One per-session host model instance. Called on the audio worker.
    fn filter(
        &self,
        session: SessionId,
        algorithm: NoiseAlgorithm,
        strength: u8,
        pcm: &mut [i16],
    ) -> Result<(), AudioError>;
    /// Enqueue an explicitly opted-in raw or processed frame for archival.
    fn archive(
        &self,
        session: SessionId,
        processed: bool,
        frame: openless_values::AudioFrame,
    ) -> Result<(), AudioError>;
    fn apply(&self, effect: HostEffect) -> BoxFuture<'_, Result<(), AudioError>>;
}
