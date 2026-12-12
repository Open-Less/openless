//! macOS platform hook wiring for the shared desktop audio recorder.
#![allow(unused_imports)]

pub use openless_tauri_shared::recorder::*;

#[path = "playback_reference.rs"]
mod playback_reference;

struct MacosRecorderHooks;

impl RecorderPlatformHooks for MacosRecorderHooks {
    fn detect_input_dropout(&self) -> bool {
        true
    }

    fn start_playback_reference(
        &self,
        stop: &std::sync::Arc<std::sync::atomic::AtomicBool>,
        diagnostics: &std::sync::Arc<CaptureDiagnostics>,
    ) -> Result<
        (
            Box<dyn std::any::Any>,
            std::sync::Arc<openless_core::ReferenceAudioBuffer>,
        ),
        RecorderError,
    > {
        let (stream, reference) = playback_reference::start(stop, diagnostics)?;
        Ok((Box::new(stream), reference))
    }

    fn mic_mode_snapshot(&self) -> Option<MicModeInfo> {
        let mode = crate::macos_mic_mode::snapshot();
        Some(MicModeInfo {
            active: mode.active.label(),
            preferred: mode.preferred.label(),
            voice_isolation_active: mode.voice_isolation_active,
        })
    }
}

pub(crate) fn init_platform_hooks() {
    install_platform_hooks(std::sync::Arc::new(MacosRecorderHooks));
}
