//! Queries macOS Control Center microphone processing mode (`AVCaptureDevice`).
//! Apple exposes `activeMicrophoneMode` and `preferredMicrophoneMode` read-only
//! per-app (`0=Standard`, `1=WideSpectrum`, `2=VoiceIsolation`) and allows
//! opening the system picker via `showSystemUserInterface(.microphoneModes)`.

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MacosMicrophoneMode {
    Standard,
    WideSpectrum,
    VoiceIsolation,
    Unknown,
}

impl MacosMicrophoneMode {
    pub fn from_raw(raw: i32) -> Self {
        match raw {
            0 => Self::Standard,
            1 => Self::WideSpectrum,
            2 => Self::VoiceIsolation,
            _ => Self::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::WideSpectrum => "WideSpectrum",
            Self::VoiceIsolation => "VoiceIsolation",
            Self::Unknown => "Unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MacosMicrophoneModeSnapshot {
    pub active: MacosMicrophoneMode,
    pub preferred: MacosMicrophoneMode,
    pub voice_isolation_active: bool,
}

#[cfg(target_os = "macos")]
mod imp {
    unsafe extern "C" {
        fn openless_macos_active_microphone_mode() -> i32;
        fn openless_macos_preferred_microphone_mode() -> i32;
        fn openless_macos_open_microphone_mode_picker() -> bool;
    }

    pub fn snapshot() -> super::MacosMicrophoneModeSnapshot {
        let active = super::MacosMicrophoneMode::from_raw(unsafe {
            openless_macos_active_microphone_mode()
        });
        let preferred = super::MacosMicrophoneMode::from_raw(unsafe {
            openless_macos_preferred_microphone_mode()
        });
        super::MacosMicrophoneModeSnapshot {
            active,
            preferred,
            voice_isolation_active: active == super::MacosMicrophoneMode::VoiceIsolation
                || preferred == super::MacosMicrophoneMode::VoiceIsolation,
        }
    }

    pub fn open_picker() -> Result<(), String> {
        let opened = unsafe { openless_macos_open_microphone_mode_picker() };
        if opened {
            Ok(())
        } else {
            Err("macOS microphone mode picker is unavailable".to_string())
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    pub fn snapshot() -> super::MacosMicrophoneModeSnapshot {
        super::MacosMicrophoneModeSnapshot {
            active: super::MacosMicrophoneMode::Unknown,
            preferred: super::MacosMicrophoneMode::Unknown,
            voice_isolation_active: false,
        }
    }

    pub fn open_picker() -> Result<(), String> {
        Err("macOS microphone mode picker is only supported on macOS".to_string())
    }
}

pub fn snapshot() -> MacosMicrophoneModeSnapshot {
    imp::snapshot()
}

pub fn open_picker() -> Result<(), String> {
    imp::open_picker()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_avcapture_microphone_mode_enum_values() {
        assert_eq!(MacosMicrophoneMode::from_raw(0), MacosMicrophoneMode::Standard);
        assert_eq!(
            MacosMicrophoneMode::from_raw(1),
            MacosMicrophoneMode::WideSpectrum
        );
        assert_eq!(
            MacosMicrophoneMode::from_raw(2),
            MacosMicrophoneMode::VoiceIsolation
        );
        assert_eq!(MacosMicrophoneMode::from_raw(-1), MacosMicrophoneMode::Unknown);
        assert_eq!(MacosMicrophoneMode::VoiceIsolation.label(), "VoiceIsolation");
    }
}
