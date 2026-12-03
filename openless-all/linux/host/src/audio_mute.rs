//! Temporary system-output mute guard while recording.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MuteBackend {
    Wpctl,
    Pactl,
}

/// Guard that restores the previous default-sink mute state on drop.
#[derive(Debug)]
pub struct AudioMuteGuard {
    inner: Option<platform::PlatformMuteGuard>,
}

impl AudioMuteGuard {
    /// Mute the default output sink unless already muted, returning a restore guard.
    pub fn activate() -> Result<Self, String> {
        Ok(Self {
            inner: Some(platform::activate()?),
        })
    }

    pub fn none() -> Self {
        Self { inner: None }
    }
}

impl Drop for AudioMuteGuard {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.take() {
            inner.restore();
        }
    }
}

pub fn parse_wpctl_muted(output: &str) -> bool {
    output.contains("[MUTED]")
}

pub fn parse_pactl_muted(output: &str) -> bool {
    let lower = output.to_ascii_lowercase();
    lower.contains("yes") || output.contains("是")
}

/// Extract the PipeWire object id returned by `wpctl inspect`. A numeric
/// object id remains stable across a default-sink change, unlike the
/// `@DEFAULT_AUDIO_SINK@` alias.
fn parse_wpctl_object_id(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let value = line.trim().strip_prefix("object.id = ")?.trim();
        (!value.is_empty() && value.chars().all(|character| character.is_ascii_digit()))
            .then(|| value.to_string())
    })
}

#[cfg(target_os = "linux")]
mod platform {
    use super::{parse_pactl_muted, parse_wpctl_muted, parse_wpctl_object_id, MuteBackend};
    use std::process::Command;

    #[derive(Debug)]
    pub struct PlatformMuteGuard {
        backend: MuteBackend,
        /// Stable sink identity captured before muting. Never restore through
        /// the then-current default after the user changes outputs.
        target: String,
        was_muted: bool,
    }

    pub fn activate() -> Result<PlatformMuteGuard, String> {
        if let Some(target) = wpctl_default_sink_id() {
            if let Ok(was_muted) = wpctl_muted(&target) {
                if !was_muted {
                    set_wpctl_muted(&target, true)?;
                }
                return Ok(PlatformMuteGuard {
                    backend: MuteBackend::Wpctl,
                    target,
                    was_muted,
                });
            }
        }
        let target = pactl_default_sink()?;
        let was_muted = pactl_muted(&target)?;
        if !was_muted {
            set_pactl_muted(&target, true)?;
        }
        Ok(PlatformMuteGuard {
            backend: MuteBackend::Pactl,
            target,
            was_muted,
        })
    }

    impl PlatformMuteGuard {
        pub fn restore(self) {
            let result = match self.backend {
                MuteBackend::Wpctl => set_wpctl_muted(&self.target, self.was_muted),
                MuteBackend::Pactl => set_pactl_muted(&self.target, self.was_muted),
            };
            if let Err(error) = result {
                log::warn!("[audio-mute] restore output mute failed: {error}");
            }
        }
    }

    fn wpctl_default_sink_id() -> Option<String> {
        let output = Command::new("wpctl")
            .args(["inspect", "@DEFAULT_AUDIO_SINK@"])
            .output()
            .ok()
            .filter(|output| output.status.success())?;
        parse_wpctl_object_id(std::str::from_utf8(&output.stdout).ok()?)
    }

    fn wpctl_muted(target: &str) -> Result<bool, String> {
        let output = Command::new("wpctl")
            .args(["get-volume", target])
            .output()
            .map_err(|error| format!("wpctl get-volume failed: {error}"))?;
        if !output.status.success() {
            return Err(std::str::from_utf8(&output.stderr)
                .unwrap_or_default()
                .trim()
                .to_string());
        }
        Ok(parse_wpctl_muted(
            std::str::from_utf8(&output.stdout).unwrap_or_default(),
        ))
    }

    fn set_wpctl_muted(target: &str, muted: bool) -> Result<(), String> {
        let value = if muted { "1" } else { "0" };
        let output = Command::new("wpctl")
            .args(["set-mute", target, value])
            .output()
            .map_err(|error| format!("wpctl set-mute failed: {error}"))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(std::str::from_utf8(&output.stderr)
                .unwrap_or_default()
                .trim()
                .to_string())
        }
    }

    fn pactl_default_sink() -> Result<String, String> {
        let output = Command::new("pactl")
            .arg("get-default-sink")
            .output()
            .map_err(|error| format!("pactl get-default-sink failed: {error}"))?;
        if !output.status.success() {
            return Err(std::str::from_utf8(&output.stderr)
                .unwrap_or_default()
                .trim()
                .to_string());
        }
        let target = std::str::from_utf8(&output.stdout).unwrap_or_default().trim();
        (!target.is_empty()).then(|| target.to_string()).ok_or_else(|| "pactl returned an empty default sink".to_string())
    }

    fn pactl_muted(target: &str) -> Result<bool, String> {
        let output = Command::new("pactl")
            .args(["get-sink-mute", target])
            .output()
            .map_err(|error| format!("pactl get-sink-mute failed: {error}"))?;
        if !output.status.success() {
            return Err(std::str::from_utf8(&output.stderr)
                .unwrap_or_default()
                .trim()
                .to_string());
        }
        Ok(parse_pactl_muted(
            std::str::from_utf8(&output.stdout).unwrap_or_default(),
        ))
    }

    fn set_pactl_muted(target: &str, muted: bool) -> Result<(), String> {
        let value = if muted { "1" } else { "0" };
        let output = Command::new("pactl")
            .args(["set-sink-mute", target, value])
            .output()
            .map_err(|error| format!("pactl set-sink-mute failed: {error}"))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(std::str::from_utf8(&output.stderr)
                .unwrap_or_default()
                .trim()
                .to_string())
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod platform {
    #[derive(Debug)]
    pub struct PlatformMuteGuard;

    pub fn activate() -> Result<PlatformMuteGuard, String> {
        Err("output mute is not supported on this platform".to_string())
    }

    impl PlatformMuteGuard {
        pub fn restore(self) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wpctl_output_parser_detects_muted_flag() {
        assert!(parse_wpctl_muted("Volume: 0.00 [MUTED]"));
        assert!(!parse_wpctl_muted("Volume: 0.82"));
    }

    #[test]
    fn pactl_output_parser_detects_muted_flag_in_any_locale() {
        assert!(parse_pactl_muted("Mute: yes"));
        assert!(parse_pactl_muted("静音：是"));
        assert!(!parse_pactl_muted("Mute: no"));
        assert!(!parse_pactl_muted("静音：否"));
    }

    #[test]
    fn wpctl_object_id_parser_rejects_aliases_and_non_numeric_values() {
        assert_eq!(
            super::parse_wpctl_object_id("object.id = 42\nnode.name = \\\"speaker\\\""),
            Some("42".into())
        );
        assert_eq!(super::parse_wpctl_object_id("object.id = @DEFAULT_AUDIO_SINK@"), None);
        assert_eq!(super::parse_wpctl_object_id("object.id = 42x"), None);
    }

    #[test]
    fn disabled_guard_is_a_noop_that_drops_without_panicking() {
        let guard = AudioMuteGuard::none();
        drop(guard);
    }
}
