//! Prefer the native PulseAudio connection, including pipewire-pulse. On a
//! standalone PipeWire desktop, pin both the server cookie and the object serial.
#[cfg(target_os = "linux")]
mod pulse;

#[cfg(target_os = "linux")]
use openless_linux_native::{audio_server, process::output_until};
#[cfg(target_os = "linux")]
use std::{
    process::Command,
    time::{Duration, Instant},
};

#[cfg(target_os = "linux")]
const COMMAND_BUDGET: Duration = Duration::from_millis(750);

#[derive(Debug, PartialEq, Eq)]
struct Sink {
    cookie: u32,
    id: String,
    serial: String,
}

#[derive(Debug, PartialEq, Eq)]
enum RestoreOutcome {
    Restored,
    NotMuted,
    InstanceChanged,
}

#[cfg(target_os = "linux")]
pub(crate) struct Mute {
    // Only the native guard selected during activation can restore the device.
    _restore: Box<dyn Send>,
}

#[cfg(target_os = "linux")]
struct WpctlGuard(Sink);

type Commands<'a> = dyn FnMut(&[&str]) -> Result<String, String> + 'a;

impl Sink {
    fn find(run: &mut Commands<'_>) -> Result<(Self, bool), String> {
        let status = run(&["status"])?;
        let cookie = pipewire_cookie(&status).ok_or("PipeWire server cookie is unavailable")?;
        let info = run(&["inspect", "@DEFAULT_AUDIO_SINK@"])?;
        let (id, serial) =
            pipewire_identity(&info).ok_or("PipeWire default sink identity is unavailable")?;
        let sink = Self {
            cookie,
            id: id.into(),
            serial: serial.into(),
        };
        let muted = sink.muted(run)?;
        Ok((sink, muted))
    }

    fn same_instance(&self, run: &mut Commands<'_>) -> Result<bool, String> {
        // Inspect the object before checking the server cookie so a restart
        // that reuses both object.id and object.serial between calls is caught.
        let info = run(&["inspect", &self.id])?;
        if pipewire_identity(&info) != Some((self.id.as_str(), self.serial.as_str())) {
            return Ok(false);
        }
        let status = run(&["status"])?;
        Ok(pipewire_cookie(&status) == Some(self.cookie))
    }

    fn muted(&self, run: &mut Commands<'_>) -> Result<bool, String> {
        parse_muted(&run(&["get-volume", &self.id])?)
    }

    fn set_muted(&self, run: &mut Commands<'_>, mute: bool) -> Result<(), String> {
        let value = if mute { "1" } else { "0" };
        run(&["set-mute", &self.id, value]).map(|_| ())
    }

    fn restore(&self, run: &mut Commands<'_>) -> Result<RestoreOutcome, String> {
        if !self.muted(run)? {
            return Ok(RestoreOutcome::NotMuted);
        }
        if !self.same_instance(run)? {
            return Ok(RestoreOutcome::InstanceChanged);
        }
        self.set_muted(run, false)?;
        if self.muted(run)? {
            return Err("audio server did not confirm output restore".into());
        }
        Ok(RestoreOutcome::Restored)
    }
}

fn acquire_sink(
    run: &mut Commands<'_>,
    rollback: &mut impl FnMut(Sink),
    cancelled: &impl Fn() -> bool,
) -> Result<Option<Sink>, String> {
    if cancelled() {
        return Ok(None);
    }
    let (sink, muted) = match Sink::find(run) {
        Ok(found) => found,
        Err(_) if cancelled() => return Ok(None),
        Err(error) => return Err(error),
    };
    if muted || cancelled() {
        return Ok(None);
    }
    match sink.same_instance(run) {
        Ok(true) => {}
        Ok(false) => return Ok(None),
        Err(_) if cancelled() => return Ok(None),
        Err(error) => return Err(error),
    }
    if cancelled() {
        return Ok(None);
    }
    let result = sink.set_muted(run, true).and_then(|_| {
        if sink.muted(run)? {
            Ok(())
        } else {
            Err("audio server did not confirm mute".into())
        }
    });
    match result {
        Ok(()) => Ok(Some(sink)),
        Err(error) => {
            // A subprocess timeout, cancellation, or failed read-back does not
            // establish that a request already delivered to the server had no effect.
            rollback(sink);
            Err(error)
        }
    }
}

fn digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn pipewire_cookie(output: &str) -> Option<u32> {
    let header = output.lines().next()?.trim_end();
    let meta = header
        .strip_prefix("PipeWire ")?
        .rsplit_once('[')?
        .1
        .strip_suffix(']')?;
    let mut cookies = meta
        .split(',')
        .filter_map(|field| field.trim().strip_prefix("cookie:"));
    let raw = cookies.next()?;
    if cookies.next().is_some() || !digits(raw) {
        return None;
    }
    raw.parse::<u32>().ok()
}

fn pipewire_identity(output: &str) -> Option<(&str, &str)> {
    fn property<'a>(output: &'a str, name: &str) -> Option<&'a str> {
        let mut values = output.lines().filter_map(|line| {
            let line = line.trim().trim_start_matches('*').trim();
            let value = line
                .strip_prefix(name)?
                .trim_start()
                .strip_prefix('=')?
                .trim();
            Some(
                value
                    .strip_prefix('"')
                    .and_then(|inner| inner.strip_suffix('"'))
                    .unwrap_or(value),
            )
        });
        let first = values.next()?;
        values.all(|other| other == first).then_some(first)
    }

    let header_id = output
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("id "))
        .and_then(|rest| rest.split_once(','))
        .map(|(id, _)| id.trim());
    let prop_id = property(output, "object.id");
    if let (Some(header), Some(prop)) = (header_id, prop_id) {
        if header != prop {
            return None;
        }
    }
    let id = prop_id.or(header_id)?;
    let serial = property(output, "object.serial")?;
    (digits(id) && digits(serial)).then_some((id, serial))
}

fn parse_muted(output: &str) -> Result<bool, String> {
    let line = output.trim().strip_prefix("Volume: ").unwrap_or_default();
    let plain = line.strip_suffix(" [MUTED]").unwrap_or(line);
    if plain.starts_with('-')
        || !plain
            .parse::<f64>()
            .is_ok_and(|v| v.is_finite() && v >= 0.0)
    {
        return Err("unexpected wpctl get-volume output".into());
    }
    Ok(plain != line)
}

#[cfg(target_os = "linux")]
impl Mute {
    pub(crate) fn activate(cancelled: &impl Fn() -> bool) -> Result<Option<Self>, String> {
        if cancelled() {
            return Ok(None);
        }
        let servers = audio_server::discover();
        if let Some(socket) = servers.pulse {
            // Never switch transports after attempting a write. A failed reply
            // cannot prove that the original server didn't process the command.
            return pulse::PulseMute::activate(&socket, cancelled).map(|guard| {
                guard.map(|value| Self {
                    _restore: Box::new(value),
                })
            });
        }
        if servers.pipewire.is_none() {
            return Err("No running audio server to mute".into());
        }
        let deadline = Instant::now() + COMMAND_BUDGET;
        let mut run = |args: &[&str]| wpctl(args, deadline, cancelled);
        let sink = acquire_sink(&mut run, &mut |sink| restore_sink(&sink, true), cancelled)?;
        Ok(sink.map(|sink| Self {
            _restore: Box::new(WpctlGuard(sink)),
        }))
    }
}

#[cfg(target_os = "linux")]
impl Drop for WpctlGuard {
    fn drop(&mut self) {
        restore_sink(&self.0, false);
    }
}

#[cfg(target_os = "linux")]
fn wpctl(
    args: &[&str],
    deadline: Instant,
    cancelled: &impl Fn() -> bool,
) -> Result<String, String> {
    let output = output_until(
        Command::new("wpctl").args(args).env("LC_ALL", "C"),
        deadline,
        1024 * 1024,
        cancelled,
    )
    .filter(|output| output.status.success())
    .ok_or("wpctl command failed, cancelled or timed out")?;
    String::from_utf8(output.stdout).map_err(|_| "Invalid wpctl output".into())
}

#[cfg(target_os = "linux")]
fn restore_sink(sink: &Sink, pending: bool) {
    let deadline = Instant::now() + COMMAND_BUDGET;
    if audio_server::discover().pipewire.is_none() {
        return;
    }
    let mut run = |args: &[&str]| wpctl(args, deadline, &|| false);
    let result = sink.restore(&mut run).and_then(|outcome| {
        if pending && outcome == RestoreOutcome::NotMuted {
            // The server may have received a timed-out write.
            std::thread::sleep(Duration::from_millis(40));
            sink.restore(&mut run)?;
        }
        Ok(())
    });
    if let Err(error) = result {
        log::warn!("[audio-mute] restore original sink: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INSPECT: &str = "id 33, type PipeWire:Interface:Node\n  * object.serial = \"65\"\n";
    const STATUS: &str = "PipeWire 'pipewire-0' [1.0.5, user@host, cookie:2556371396]";

    #[test]
    fn accepts_wireplumber_header_ids_and_explicit_properties() {
        assert_eq!(pipewire_cookie(STATUS), Some(2556371396));
        assert_eq!(
            pipewire_cookie("PipeWire 'pw' [1.0, cookie:1, cookie:2]"),
            None
        );
        assert_eq!(pipewire_identity(INSPECT), Some(("33", "65")));
        assert_eq!(
            pipewire_identity(&format!("{INSPECT}  * object.id = \"25\"")),
            None
        );
        assert!(parse_muted("Volume: 1.00 [MUTED]").unwrap());
        assert!(parse_muted("No device").is_err());
    }

    #[test]
    fn restore_never_unmutes_a_replacement_or_an_already_unmuted_device() {
        let sink = Sink {
            cookie: 2556371396,
            id: "33".into(),
            serial: "65".into(),
        };
        for (muted, status, serial, outcome) in [
            (true, "cookie:42", "65", RestoreOutcome::InstanceChanged),
            (
                true,
                "cookie:2556371396",
                "66",
                RestoreOutcome::InstanceChanged,
            ),
            (false, "cookie:2556371396", "65", RestoreOutcome::NotMuted),
        ] {
            let result = sink.restore(&mut |args| {
                Ok(match args {
                    ["get-volume", "33"] if muted => "Volume: 1.00 [MUTED]".into(),
                    ["get-volume", "33"] => "Volume: 1.00".into(),
                    ["status"] => format!("PipeWire 'pipewire-0' [1.0, {status}]"),
                    ["inspect", "33"] => INSPECT.replace("65", serial),
                    _ => panic!("unexpected mutation: {args:?}"),
                })
            });
            assert_eq!(result.unwrap(), outcome);
        }
    }

    #[test]
    fn cancellation_and_failed_writes_respect_original_ownership() {
        let mut rollbacks = 0;
        let mut run = |args: &[&str]| {
            Ok(match args {
                ["status"] => STATUS.into(),
                ["inspect", "@DEFAULT_AUDIO_SINK@" | "33"] => INSPECT.into(),
                ["get-volume", "33"] => "Volume: 1.00".into(),
                ["set-mute", "33", "1"] => return Err("deadline exceeded".into()),
                _ => panic!("unexpected request {args:?}"),
            })
        };
        assert_eq!(
            acquire_sink(&mut run, &mut |_| panic!(), &|| true),
            Ok(None)
        );
        assert!(acquire_sink(
            &mut run,
            &mut |sink| {
                assert_eq!(sink.id, "33");
                rollbacks += 1;
            },
            &|| false
        )
        .is_err());
        assert_eq!(rollbacks, 1);
    }
}
