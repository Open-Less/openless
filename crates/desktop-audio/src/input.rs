//! Input negotiation shared by every desktop host. The backend builds the
//! callback. This module decides which native configurations are safe to try.
use cpal::traits::{DeviceTrait, HostTrait};
use std::time::Instant;
use thiserror::Error;

#[derive(Debug, Error, Clone)]
pub enum InputError {
    #[error("audio startup cancelled")]
    Cancelled,
    #[error("microphone permission denied")]
    PermissionDenied,
    #[error("no microphone input device detected")]
    NoInputDevice,
    #[error("audio engine failed: {0}")]
    EngineFailed(String),
}

impl InputError {
    pub fn stops_retry(&self) -> bool {
        matches!(self, Self::PermissionDenied | Self::Cancelled)
    }
}

pub fn capture_time(info: &cpal::InputCallbackInfo) -> Instant {
    let now = Instant::now();
    let timestamp = info.timestamp();
    match timestamp.callback.checked_duration_since(timestamp.capture) {
        Some(delay) => now.checked_sub(delay).unwrap_or(now),
        None => timestamp
            .capture
            .checked_duration_since(timestamp.callback)
            .and_then(|ahead| now.checked_add(ahead))
            .unwrap_or(now),
    }
}

pub fn device_name(device: &cpal::Device) -> Result<String, cpal::Error> {
    device.description().map(|desc| desc.name().to_owned())
}

fn default_input_matches_preference(
    preferred: Option<&str>,
    default_name: impl FnOnce() -> Option<String>,
) -> bool {
    match preferred.map(str::trim).filter(|name| !name.is_empty()) {
        None => true,
        Some(preferred) => default_name().as_deref() == Some(preferred),
    }
}

pub fn select_input_device(
    host: &cpal::Host,
    preference: Option<&str>,
) -> Result<cpal::Device, InputError> {
    let preferred = preference.map(str::trim).filter(|name| !name.is_empty());
    let default = match host
        .default_input_device()
        .map(crate::session_device)
        .transpose()
    {
        Ok(device) => device,
        Err(error) => {
            let error = classify_input_error("default endpoint", error);
            if error.stops_retry() {
                return Err(error);
            }
            log::warn!("[audio] default input unavailable: {error}");
            None
        }
    };
    if let Some(device) = &default {
        if default_input_matches_preference(preferred, || device_name(device).ok()) {
            return Ok(default.expect("matched default input"));
        }
    }
    let mut first = None;
    for device in host
        .input_devices()
        .map_err(|error| classify_input_error("input_devices", error))?
    {
        if let Some(preferred) = preferred {
            if device_name(&device).ok().as_deref() == Some(preferred) {
                return Ok(device);
            }
        }
        if first.is_none() {
            first = Some(device);
        }
        if preferred.is_none() {
            break;
        }
    }
    if preferred.is_some() {
        log::warn!("[audio] saved microphone unavailable; using system default");
    }
    // A Linux backend without a default may expose only the playback monitor.
    // Let the host try its next transport rather than capture speaker output.
    if cfg!(target_os = "linux") {
        default
    } else {
        default.or(first)
    }
    .ok_or(InputError::NoInputDevice)
}

pub fn start_native_input<T>(
    device: &cpal::Device,
    mut start: impl FnMut(cpal::SupportedStreamConfig) -> Result<T, InputError>,
) -> Result<T, InputError> {
    let mut native = None;
    let initial_error = match device.default_input_config() {
        Ok(config) => {
            native = Some(config);
            match start(config) {
                Ok(stream) => return Ok(stream),
                Err(error) => error,
            }
        }
        Err(error) => classify_input_error("default_input_config", error),
    };
    if initial_error.stops_retry() || matches!(initial_error, InputError::NoInputDevice) {
        return Err(initial_error);
    }
    let ranges = match device.supported_input_configs() {
        Ok(ranges) => ranges,
        Err(error) => {
            let reason = classify_input_error("supported_input_configs", error);
            return Err(if reason.stops_retry() {
                reason
            } else {
                initial_error
            });
        }
    };
    try_input_candidates(
        native_input_alternatives(native.as_ref(), ranges),
        initial_error,
        start,
    )
}

pub fn try_input_candidates<T, U>(
    candidates: impl IntoIterator<Item = T>,
    mut last_error: InputError,
    mut start: impl FnMut(T) -> Result<U, InputError>,
) -> Result<U, InputError> {
    if last_error.stops_retry() {
        return Err(last_error);
    }
    for candidate in candidates {
        match start(candidate) {
            Ok(stream) => return Ok(stream),
            Err(error) if error.stops_retry() => return Err(error),
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

fn native_input_alternatives(
    default: Option<&cpal::SupportedStreamConfig>,
    ranges: impl IntoIterator<Item = cpal::SupportedStreamConfigRange>,
) -> Vec<cpal::SupportedStreamConfig> {
    let native_rate = default.map(|config| config.sample_rate());
    let mut candidates = Vec::new();
    for range in ranges {
        let min = range.min_sample_rate();
        let max = range.max_sample_rate();
        for rate in [native_rate.unwrap_or(max).clamp(min, max), min, max] {
            let candidate = range.with_sample_rate(rate);
            let same = |other: &cpal::SupportedStreamConfig| {
                other.config() == candidate.config()
                    && other.sample_format() == candidate.sample_format()
            };
            if !default.is_some_and(same) && !candidates.iter().any(same) {
                candidates.push(candidate);
            }
        }
    }
    candidates
}

/// CPAL wraps native errors with localized messages. Prefer the stable kind
/// and use driver text only for otherwise unclassified backend failures.
pub fn classify_input_error(operation: &str, error: cpal::Error) -> InputError {
    match error.kind() {
        cpal::ErrorKind::DeviceNotAvailable => return InputError::NoInputDevice,
        cpal::ErrorKind::PermissionDenied => return InputError::PermissionDenied,
        cpal::ErrorKind::BackendError | cpal::ErrorKind::Other => {
            let message = error.to_string().to_lowercase();
            if is_no_device_error(&message) {
                return InputError::NoInputDevice;
            }
            if is_microphone_denial(&message) {
                return InputError::PermissionDenied;
            }
        }
        _ => {}
    }
    InputError::EngineFailed(format!("{operation}: {error}"))
}

fn is_microphone_denial(lower: &str) -> bool {
    let reason = lower.trim().trim_end_matches('.');
    let detail = reason.rsplit(':').next().unwrap_or(reason).trim();
    matches!(reason, "permission denied" | "access denied" | "not authorized")
        || matches!(
            detail,
            "microphone permission denied"
                | "microphone access denied"
                | "microphone access was denied"
                | "not authorized to access the microphone"
                | "not authorized to access audio input"
                | "audio input permission denied"
                | "recording permission denied"
        )
}

fn is_no_device_error(lower: &str) -> bool {
    [
        "no default input device",
        "no default input",
        "no input device",
        "no device",
        "device not found",
        "device not available",
        "not connected",
        "unplugged",
        "disconnected",
    ]
    .iter()
    .any(|pattern| lower.contains(pattern))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpal::SampleFormat;
    #[test]
    fn saved_default_microphone_matches_a_trimmed_device_name() {
        for preferred in [None, Some("  ")] {
            assert!(default_input_matches_preference(preferred, || {
                panic!("the default path should not request the device description")
            }));
        }
        let builtin = || Some("MacBook Air麦克风".into());
        assert!(default_input_matches_preference(
            Some(" MacBook Air麦克风 "),
            builtin
        ));
        assert!(!default_input_matches_preference(
            Some("外接麦克风"),
            builtin
        ));
        assert!(!default_input_matches_preference(
            Some("外接麦克风"),
            || None
        ));
    }

    #[test]
    fn native_alternatives_preserve_channels_format_and_advertised_rates() {
        let range = cpal::SupportedStreamConfigRange::new(
            2,
            44_100,
            48_000,
            cpal::SupportedBufferSize::Unknown,
            SampleFormat::F32,
        );
        let native = range.with_sample_rate(48_000);
        let alternatives = native_input_alternatives(Some(&native), [range, range]);
        assert_eq!(alternatives.len(), 1);
        assert_eq!(alternatives[0].channels(), 2);
        assert_eq!(alternatives[0].sample_format(), SampleFormat::F32);
        assert_eq!(alternatives[0].sample_rate(), 44_100);
    }

    #[test]
    fn startup_uses_candidates_in_order_and_stops_after_success() {
        let mut attempted = Vec::new();
        let result = try_input_candidates(
            ["native", "alternative", "other device"],
            InputError::NoInputDevice,
            |candidate| {
                attempted.push(candidate);
                if candidate == "alternative" {
                    Ok(candidate)
                } else {
                    Err(InputError::EngineFailed(candidate.into()))
                }
            },
        )
        .unwrap();
        assert_eq!(result, "alternative");
        assert_eq!(attempted, ["native", "alternative"]);
    }

    #[test]
    fn permission_failure_never_probes_more_devices() {
        let mut attempts = 0;
        let result: Result<(), _> = try_input_candidates([1, 2], InputError::NoInputDevice, |_| {
            attempts += 1;
            Err(InputError::PermissionDenied)
        });
        assert!(matches!(result, Err(InputError::PermissionDenied)));
        assert_eq!(attempts, 1);
    }

    #[test]
    fn no_device_errors_are_recognized() {
        for message in [
            "no default input device",
            "No input device is available",
            "device not found",
            "default device is not connected",
            "unplugged microphone",
        ] {
            assert!(
                super::is_no_device_error(&message.to_lowercase()),
                "should classify as no-device: {message}"
            );
        }
    }

    #[test]
    fn only_explicit_denials_stop_device_fallback() {
        use cpal::ErrorKind::{BackendError, Other};
        for kind in [BackendError, Other] {
            let classify =
                |text| classify_input_error("start", cpal::Error::with_message(kind, text));
            for message in [
                "Permission denied",
                "CoreAudio: microphone access denied.",
                "not authorized to access audio input",
            ] {
                assert!(
                    matches!(classify(message), InputError::PermissionDenied),
                    "{message}"
                );
            }
            for message in [
                "access denied by another stream",
                "microphone access denied by another stream",
                "system audio recording permission denied",
                "realtime scheduling permission denied",
                "authorization timed out",
                "device denied the requested sample rate",
                "permission granted but format unavailable",
            ] {
                assert!(
                    matches!(classify(message), InputError::EngineFailed(_)),
                    "{message}"
                );
            }
        }
    }

    #[test]
    fn permission_errors_are_not_no_device() {
        for message in ["access denied", "permission denied", "not authorized"] {
            assert!(
                !super::is_no_device_error(&message.to_lowercase()),
                "should NOT classify as no-device: {message}"
            );
        }
    }

    #[test]
    fn localized_native_input_errors_keep_their_kind_at_every_stage() {
        use cpal::ErrorKind::*;
        for operation in [
            "default_input_config",
            "input_devices",
            "build_input_stream",
        ] {
            let denied = cpal::Error::with_message(PermissionDenied, "拒绝访问");
            let missing = cpal::Error::with_message(DeviceNotAvailable, "デバイスが見つかりません");
            let unrelated =
                cpal::Error::with_message(DeviceBusy, "access denied by another stream");
            assert!(matches!(
                classify_input_error(operation, denied),
                InputError::PermissionDenied
            ));
            assert!(matches!(
                classify_input_error(operation, missing),
                InputError::NoInputDevice
            ));
            assert!(matches!(
                classify_input_error(operation, unrelated),
                InputError::EngineFailed(_)
            ));
        }
    }

    #[test]
    fn a_terminal_input_error_never_touches_another_driver() {
        for failure in [InputError::Cancelled, InputError::PermissionDenied] {
            let result: Result<(), _> =
                try_input_candidates([1, 2], failure, |_| panic!("tried another input"));
            assert!(result.unwrap_err().stops_retry());
        }
    }
}
