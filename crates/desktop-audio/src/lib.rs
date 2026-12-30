//! Desktop audio policies shared by the GPUI app and Linux CLI.

pub mod backlog;
pub mod cue;
pub mod input;
pub mod preview;
pub mod playback;
mod mute;
mod session;
mod startup;
pub use session::{abort_input_start, CaptureLease, StartError};
pub use startup::{wait_for_input, InputStartError};

/// Select the current physical endpoint once per session. WASAPI virtual
/// defaults can follow unrelated system changes during an active recording.
/// A disappearing endpoint still reports a real device loss to the caller.
pub fn session_device(device: cpal::Device) -> Result<cpal::Device, cpal::Error> {
    #[cfg(windows)]
    return device.snapshot_endpoint();

    #[cfg(not(windows))]
    Ok(device)
}

/// A timing discontinuity invalidates echo history without ending a recording.
pub fn reference_is_discontinuous(error: &cpal::Error) -> bool {
    error.kind() != cpal::ErrorKind::RealtimeDenied
}

/// CPAL uses its stream error callback for both failures and notifications.
/// A glitch or a successfully rerouted stream can still deliver the next frame.
/// A failed build or play call is always returned to the caller as an error.
pub fn stream_has_failed(error: &cpal::Error) -> bool {
    !matches!(
        error.kind(),
        cpal::ErrorKind::Xrun | cpal::ErrorKind::DeviceChanged | cpal::ErrorKind::RealtimeDenied
    )
}

#[cfg(test)]
mod tests {
    use super::{reference_is_discontinuous, stream_has_failed};
    use cpal::ErrorKind::*;

    #[test]
    fn echo_history_survives_only_scheduling_notices() {
        for kind in [Xrun, DeviceChanged, StreamInvalidated, DeviceNotAvailable] {
            assert!(reference_is_discontinuous(&kind.into()));
        }
        assert!(!reference_is_discontinuous(&RealtimeDenied.into()));
    }

    #[test]
    fn notifications_do_not_throw_away_a_working_stream() {
        for kind in [Xrun, DeviceChanged, RealtimeDenied] {
            assert!(!stream_has_failed(&kind.into()));
        }
        for kind in [
            PermissionDenied,
            DeviceNotAvailable,
            StreamInvalidated,
            BackendError,
        ] {
            assert!(stream_has_failed(&kind.into()));
        }
    }
}
