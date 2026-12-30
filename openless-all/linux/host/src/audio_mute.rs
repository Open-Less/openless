#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MuteBackend {
    Wpctl,
    Pactl,
}

impl MuteBackend {
    fn from_token(token: &str) -> Option<Self> {
        match token.trim().to_ascii_lowercase().as_str() {
            "wpctl" => Some(Self::Wpctl),
            "pactl" => Some(Self::Pactl),
            _ => None,
        }
    }
}

fn parse_mute_spec(spec: &str) -> Vec<MuteBackend> {
    let mut ordered = Vec::new();
    for token in spec.split(',') {
        if let Some(backend) = MuteBackend::from_token(token) {
            if !ordered.contains(&backend) {
                ordered.push(backend);
            }
        }
    }
    ordered
}

/// OPENLESS_LINUX_BACKEND_MUTE accepts a single value or a comma list
/// (e.g. "pactl"). Named backends come first in the given order; unmentioned
/// backends are appended in the historical default order. Unknown tokens are
/// ignored. When the mute feature is disabled, callers never reach the
/// platform activate() path, so this ordering adds no volume/tool call.
fn ordered_mute_backends(spec: Option<&str>) -> Vec<MuteBackend> {
    let mut ordered = spec.map(parse_mute_spec).unwrap_or_default();
    for backend in [MuteBackend::Wpctl, MuteBackend::Pactl] {
        if !ordered.contains(&backend) {
            ordered.push(backend);
        }
    }
    ordered
}

fn env_mute_backends() -> Vec<MuteBackend> {
    ordered_mute_backends(
        crate::backend_options::get("mute"),
    )
}

#[derive(Debug)]
pub struct AudioMuteGuard {
    inner: Option<platform::PlatformMuteGuard>,
}

impl AudioMuteGuard {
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

fn parse_wpctl_muted(output: &str) -> Option<bool> {
    // An unrecognized response is not evidence that the user was unmuted.
    let mut fields = output.trim().strip_prefix("Volume:")?.split_whitespace();
    let volume = fields.next()?.parse::<f32>().ok()?;
    if !volume.is_finite() || volume < 0.0 {
        return None;
    }
    match (fields.next(), fields.next()) {
        (None, None) => Some(false),
        (Some("[MUTED]"), None) => Some(true),
        _ => None,
    }
}

pub fn parse_pactl_muted(output: &str) -> bool {
    let lower = output.to_ascii_lowercase();
    lower.contains("yes") || output.contains("是")
}

fn parse_wpctl_object_id(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let value = line.trim().strip_prefix("object.id = ")?.trim();
        (!value.is_empty() && value.chars().all(|character| character.is_ascii_digit()))
            .then(|| value.to_string())
    })
}

#[cfg(target_os = "linux")]
mod platform {
    use super::{
        env_mute_backends, parse_pactl_muted, parse_wpctl_muted, parse_wpctl_object_id,
        MuteBackend,
    };
    use std::{process::Command, sync::Mutex};

    // Serialize the read/change/restore sequence per process. Two overlapping
    // captures must not mistake our temporary mute for the user's baseline.
    static OUTPUTS: Mutex<Vec<Output>> = Mutex::new(Vec::new());

    struct Output {
        sink: PlatformMuteGuard,
        users: usize,
        changed: bool,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct PlatformMuteGuard {
        backend: MuteBackend,
        target: String,
    }

    pub fn activate() -> Result<PlatformMuteGuard, String> {
        let mut outputs = OUTPUTS.lock().unwrap_or_else(|e| e.into_inner());
        let mut last_error = None;
        for backend in env_mute_backends() {
            let attempt = (|| -> Result<(PlatformMuteGuard, bool), String> {
                match backend {
                    MuteBackend::Wpctl => {
                        let target = wpctl_default_sink_id()
                            .ok_or_else(|| "wpctl is unavailable or PipeWire is not running".to_string())?;
                        let sink = PlatformMuteGuard {
                            backend: MuteBackend::Wpctl,
                            target,
                        };
                        let muted = sink.muted()?;
                        Ok((sink, muted))
                    }
                    MuteBackend::Pactl => {
                        let sink = PlatformMuteGuard {
                            backend: MuteBackend::Pactl,
                            target: pactl_default_sink()?,
                        };
                        let muted = sink.muted()?;
                        Ok((sink, muted))
                    }
                }
            })();
            match attempt {
                Ok((sink, muted)) => {
                    return acquire(&mut outputs, sink, muted, |s| s.set(true));
                }
                // An explicitly ordered backend that is unavailable falls
                // through to the next one; the last error is reported only
                // when every backend failed to even read its mute state.
                Err(error) => last_error = Some(error),
            }
        }
        Err(last_error.unwrap_or_else(|| "no audio mute backend is available".into()))
    }

    fn acquire(
        outputs: &mut Vec<Output>,
        sink: PlatformMuteGuard,
        muted: bool,
        change: impl FnOnce(&PlatformMuteGuard) -> Result<(), String>,
    ) -> Result<PlatformMuteGuard, String> {
        if let Some(active) = outputs.iter_mut().find(|entry| entry.sink == sink) {
            active.users += 1;
            // Overlapping capture on an already-managed sink: no new write.
        } else {
            if !muted {
                change(&sink)?;
            }
            outputs.push(Output {
                sink: sink.clone(),
                users: 1,
                changed: !muted,
            });
        }
        Ok(sink)
    }

    /// Whether dropping the last guard must issue an unmute write: only
    /// when this process changed the mute state and no users remain.
    /// A pre-muted sink (`changed=false`) is never written on restore.
    fn release(outputs: &mut Vec<Output>, sink: &PlatformMuteGuard) -> bool {
        let Some(index) = outputs.iter().position(|entry| entry.sink == *sink) else {
            return false;
        };
        outputs[index].users -= 1;
        let users = outputs[index].users;
        let changed = outputs[index].changed;
        if users == 0 {
            outputs.swap_remove(index);
        }
        users == 0 && changed
    }

    fn restore_with(
        mut read: impl FnMut() -> Result<bool, String>,
        mut unmute: impl FnMut() -> Result<(), String>,
        mut wait: impl FnMut(),
    ) -> Result<(), String> {
        for attempt in 0..3 {
            if attempt > 0 {
                wait();
            }
            match read() {
                Ok(false) => return Ok(()),
                Ok(true) => (),
                // Retry the probe, not a blind write that may trigger an OSD.
                Err(_) => continue,
            }
            if unmute().is_ok() && matches!(read(), Ok(false)) {
                return Ok(());
            }
        }
        Err("output still muted or unavailable".into())
    }

    impl PlatformMuteGuard {
        fn muted(&self) -> Result<bool, String> {
            match self.backend {
                MuteBackend::Wpctl => wpctl_muted(&self.target),
                MuteBackend::Pactl => pactl_muted(&self.target),
            }
        }
        fn set(&self, muted: bool) -> Result<(), String> {
            match self.backend {
                MuteBackend::Wpctl => set_wpctl_muted(&self.target, muted),
                MuteBackend::Pactl => set_pactl_muted(&self.target, muted),
            }
        }
        pub fn restore(self) {
            let mut outputs = OUTPUTS.lock().unwrap_or_else(|e| e.into_inner());
            if !release(&mut outputs, &self) {
                // No write: shared guard or pre-muted sink.
                return;
            }
            if let Err(error) = restore_with(
                || self.muted(),
                || self.set(false),
                || std::thread::sleep(std::time::Duration::from_millis(40)),
            ) {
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
            .env("LC_ALL", "C")
            .args(["get-volume", target])
            .output()
            .map_err(|error| format!("wpctl get-volume failed: {error}"))?;
        if !output.status.success() {
            return Err(std::str::from_utf8(&output.stderr)
                .unwrap_or_default()
                .trim()
                .to_string());
        }
        parse_wpctl_muted(std::str::from_utf8(&output.stdout).unwrap_or_default())
            .ok_or_else(|| "wpctl returned an unknown mute state".into())
    }

    fn set_wpctl_muted(target: &str, muted: bool) -> Result<(), String> {
        log::info!("[audio-mute] mute_write_attempted=true tool=\"wpctl\"");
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
        let target = std::str::from_utf8(&output.stdout)
            .unwrap_or_default()
            .trim();
        (!target.is_empty())
            .then(|| target.to_string())
            .ok_or_else(|| "pactl returned an empty default sink".to_string())
    }

    fn pactl_muted(target: &str) -> Result<bool, String> {
        let output = Command::new("pactl")
            .env("LC_ALL", "C")
            .args(["get-sink-mute", target])
            .output()
            .map_err(|error| format!("pactl get-sink-mute failed: {error}"))?;
        if !output.status.success() {
            return Err(std::str::from_utf8(&output.stderr)
                .unwrap_or_default()
                .trim()
                .to_string());
        }
        let text = std::str::from_utf8(&output.stdout)
            .unwrap_or_default()
            .trim();
        match text {
            "Mute: yes" | "Mute: no" => Ok(parse_pactl_muted(text)),
            _ => Err("pactl returned an unknown mute state".into()),
        }
    }

    fn set_pactl_muted(target: &str, muted: bool) -> Result<(), String> {
        log::info!("[audio-mute] mute_write_attempted=true tool=\"pactl\"");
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
    #[cfg(test)]
    mod tests {
        use super::*;
        use std::cell::Cell;

        #[test]
        fn overlapping_recordings_restore_once_in_either_order() {
            for reverse in [true, false] {
                let mut outputs = Vec::new();
                let sink = PlatformMuteGuard {
                    backend: MuteBackend::Pactl,
                    target: "speaker".into(),
                };
                let a = acquire(&mut outputs, sink.clone(), false, |_| Ok(())).unwrap();
                let b = acquire(&mut outputs, sink, true, |_| panic!()).unwrap();
                let (first, last) = if reverse { (b, a) } else { (a, b) };
                assert!(!release(&mut outputs, &first));
                assert!(release(&mut outputs, &last));
                assert!(outputs.is_empty());
            }
        }

        #[test]
        fn preexisting_mute_and_manual_unmute_are_not_overwritten() {
            let mut outputs = Vec::new();
            let sink = PlatformMuteGuard {
                backend: MuteBackend::Pactl,
                target: "speaker".into(),
            };
            let guard = acquire(&mut outputs, sink, true, |_| panic!()).unwrap();
            assert!(!release(&mut outputs, &guard));
            assert!(outputs.is_empty());
            restore_with(|| Ok(false), || panic!(), || panic!()).unwrap();
        }

        #[test]
        fn unavailable_state_never_triggers_a_blind_unmute() {
            assert!(restore_with(|| Err("offline".into()), || panic!(), || {}).is_err());
            let mut reads = [Err("busy".into()), Ok(false)].into_iter();
            restore_with(|| reads.next().unwrap(), || panic!(), || {}).unwrap();
        }

        #[test]
        fn failed_readback_does_not_repeat_a_successful_write() {
            let mut reads =
                [Ok(true), Err("busy".into()), Err("busy".into()), Ok(false)].into_iter();
            let mut writes = 0;
            restore_with(
                || reads.next().unwrap(),
                || {
                    writes += 1;
                    Ok(())
                },
                || {},
            )
            .unwrap();
            assert_eq!(writes, 1);
        }

        #[test]
        fn transient_failure_and_silent_noop_are_retried_with_readback() {
            let writes = Cell::new(0);
            restore_with(
                || Ok(writes.get() < 3),
                || {
                    writes.set(writes.get() + 1);
                    if writes.get() == 1 {
                        Err("busy".into())
                    } else {
                        Ok(())
                    }
                },
                || {},
            )
            .unwrap();
            assert_eq!(writes.get(), 3);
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
        assert_eq!(parse_wpctl_muted("Volume: 0.00 [MUTED]"), Some(true));
        assert_eq!(parse_wpctl_muted("Volume: 0.82\n"), Some(false));
        for text in [
            "",
            "Volume:",
            "Volume: NaN",
            "Volume: 0.82 [UNKNOWN]",
            "busy",
        ] {
            assert_eq!(parse_wpctl_muted(text), None);
        }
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
        assert_eq!(
            super::parse_wpctl_object_id("object.id = @DEFAULT_AUDIO_SINK@"),
            None
        );
        assert_eq!(super::parse_wpctl_object_id("object.id = 42x"), None);
    }

    #[test]
    fn env_mute_order_puts_named_backends_first_then_defaults_without_duplicates() {
        assert_eq!(
            ordered_mute_backends(Some("pactl")),
            vec![MuteBackend::Pactl, MuteBackend::Wpctl]
        );
        assert_eq!(
            ordered_mute_backends(Some("wpctl,pactl,wpctl,bogus")),
            vec![MuteBackend::Wpctl, MuteBackend::Pactl]
        );
        assert_eq!(
            ordered_mute_backends(None),
            vec![MuteBackend::Wpctl, MuteBackend::Pactl]
        );
        assert_eq!(
            ordered_mute_backends(Some("")),
            vec![MuteBackend::Wpctl, MuteBackend::Pactl]
        );
    }

    #[test]
    fn disabled_guard_is_a_noop_that_drops_without_panicking() {
        let guard = AudioMuteGuard::none();
        drop(guard);
    }
}
