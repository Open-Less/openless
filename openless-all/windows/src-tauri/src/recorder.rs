//! Windows platform hook wiring for the shared desktop audio recorder.
#![allow(unused_imports)]

pub use openless_tauri_shared::recorder::*;

#[path = "playback_reference.rs"]
mod playback_reference;

struct WindowsRecorderHooks;

impl RecorderPlatformHooks for WindowsRecorderHooks {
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
}

pub(crate) fn init_platform_hooks() {
    install_platform_hooks(std::sync::Arc::new(WindowsRecorderHooks));
}
