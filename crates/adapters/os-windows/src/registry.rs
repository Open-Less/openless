use crate::RunEntry;
use openless_lifecycle_contract::{PermissionStatus, PlatformError, RegistrationStatus};

impl RunEntry {
    fn executable_name(&self) -> &str {
        self.command()
            .trim_matches('"')
            .rsplit('\\')
            .next()
            .unwrap_or_default()
    }

    pub(super) fn startup(
        &self,
        stored: Option<&str>,
        enable: Option<bool>,
        write: impl FnOnce(Option<&str>) -> bool,
    ) -> Result<RegistrationStatus, PlatformError> {
        let current = stored.is_some_and(|value| self.matches(value));
        let desired = enable.unwrap_or(current);
        let update = match enable {
            Some(true) => !current,
            Some(false) => stored.is_some(),
            None => false,
        };
        // A different executable or a command with switches is not a moved install.
        if update
            && let Some(value) = stored
            && !current
        {
            let path = value
                .strip_prefix('"')
                .and_then(|path| path.strip_suffix('"'))
                .unwrap_or(value);
            let previous = RunEntry::new(path).map_err(|_| PlatformError::PermissionDenied)?;
            if !previous
                .executable_name()
                .eq_ignore_ascii_case(self.executable_name())
            {
                return Err(PlatformError::PermissionDenied);
            }
        }
        if update && !write(desired.then_some(self.command())) {
            return Err(PlatformError::PermissionDenied);
        }
        Ok(if desired {
            RegistrationStatus::Enabled
        } else {
            RegistrationStatus::Disabled
        })
    }
}

pub(super) fn microphone(mut denied: impl FnMut(bool, bool) -> bool) -> PermissionStatus {
    if [false, true]
        .into_iter()
        .any(|machine| denied(machine, false) || denied(machine, true))
    {
        PermissionStatus::Denied
    } else {
        PermissionStatus::Granted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_queries_are_read_only_and_explicit_changes_replace_or_remove_a_moved_install() {
        let current = RunEntry::new(r"D:\Programs\OpenLess.exe").unwrap();
        let old = r#""C:\Previous Install\OpenLess.exe""#;
        let mut stored = Some(old.to_owned());
        for (change, expected, command) in [
            (None, RegistrationStatus::Disabled, Some(old)),
            (
                Some(true),
                RegistrationStatus::Enabled,
                Some(current.command()),
            ),
            (None, RegistrationStatus::Enabled, Some(current.command())),
            (Some(false), RegistrationStatus::Disabled, None),
        ] {
            let before = stored.clone();
            let status = current.startup(before.as_deref(), change, |new| {
                stored = new.map(str::to_owned);
                true
            });
            assert_eq!(status, Ok(expected));
            assert_eq!(stored.as_deref(), command);
        }
        for foreign in [r#""C:\Other.exe""#, r#""D:\Programs\OpenLess.exe" --other"#] {
            assert_eq!(
                current.startup(Some(foreign), Some(true), |_| true),
                Err(PlatformError::PermissionDenied)
            );
        }
        assert_eq!(
            current.startup(Some(old), Some(false), |_| false),
            Err(PlatformError::PermissionDenied)
        );
        assert_eq!(
            current.startup(Some(old), Some(true), |_| false),
            Err(PlatformError::PermissionDenied)
        );
    }

    #[test]
    fn microphone_denials_cover_the_machine_and_user_desktop_toggles() {
        for blocked in [(false, true), (true, true), (true, false), (false, false)] {
            assert_eq!(
                microphone(|machine, desktop| (machine, desktop) == blocked),
                PermissionStatus::Denied
            );
        }
        assert_eq!(microphone(|_, _| false), PermissionStatus::Granted);
    }
}
