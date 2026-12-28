//! Current-user access to the OpenLess speech text service.
//! The system's selected keyboard, default languages and conversion mode
//! are never part of our settings transaction.

#[cfg(windows)]
mod native;
#[cfg(windows)]
pub use native::{apply, status};

use openless_core::shared_types::{WindowsImeInstallState as Install, WindowsImeStatus};

struct Registration {
    native_dll: Option<String>,
    libraries_present: bool,
    speech: bool,
    capabilities: bool,
    legacy_keyboard: bool,
    user_override: bool,
    any_entry: bool,
}

impl Registration {
    fn state(&self) -> Install {
        if self.legacy_keyboard || self.user_override {
            Install::RegistrationBroken
        } else if !self.any_entry {
            Install::NotInstalled
        } else if self.libraries_present && self.speech && self.capabilities {
            Install::Installed
        } else {
            Install::RegistrationBroken
        }
    }

    fn status(
        self,
        requested: bool,
        enabled: impl FnOnce() -> Result<bool, String>,
    ) -> WindowsImeStatus {
        let state = self.state();
        let (using_tsf_backend, message) = match state {
            Install::Installed => match enabled() {
                Ok(true) if requested => (true, "The OpenLess speech service is enabled"),
                Ok(true) => (false, "Another insertion method is selected"),
                Ok(false) => (
                    false,
                    "The OpenLess speech service is disabled for this user",
                ),
                Err(_) => (false, "The speech service state could not be verified"),
            },
            Install::RegistrationBroken if self.user_override => (
                false,
                "A per-user registration overrides the installed speech service",
            ),
            Install::RegistrationBroken if self.legacy_keyboard => (
                false,
                "An outdated OpenLess keyboard registration remains. Repair the installation",
            ),
            Install::RegistrationBroken => (
                false,
                "The speech service registration is incomplete. Repair the installation",
            ),
            _ => (false, "The OpenLess speech service is not installed"),
        };
        WindowsImeStatus {
            state,
            using_tsf_backend,
            message: message.into(),
            dll_path: self.native_dll,
        }
    }
}

// Read and write in one apartment. The settings receipt is created only
// after verification, so an unacknowledged change must be undone here.
fn set_verified(
    desired: bool,
    mut read: impl FnMut() -> Result<bool, String>,
    mut write: impl FnMut(bool) -> Result<(), String>,
) -> Result<(), String> {
    let previous = read()?;
    if previous == desired {
        return Ok(());
    }
    write(desired)?;
    match read() {
        Ok(enabled) if enabled == desired => Ok(()),
        Ok(_) => Err("Windows did not change the speech service setting".into()),
        Err(error) => {
            write(previous).map_err(|rollback| {
                format!("Speech service verification and rollback failed ({error}, {rollback})")
            })?;
            if read() != Ok(previous) {
                return Err("Could not verify the previous speech service setting".into());
            }
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed() -> Registration {
        Registration {
            native_dll: Some("OpenLessIme.dll".into()),
            libraries_present: true,
            speech: true,
            capabilities: true,
            legacy_keyboard: false,
            user_override: false,
            any_entry: true,
        }
    }

    #[test]
    fn incomplete_registration_and_machine_keyboard_remnants_never_open_com() {
        for registration in [
            Registration {
                libraries_present: false,
                ..installed()
            },
            Registration {
                speech: false,
                ..installed()
            },
            Registration {
                capabilities: false,
                ..installed()
            },
            Registration {
                user_override: true,
                ..installed()
            },
            Registration {
                legacy_keyboard: true,
                ..installed()
            },
        ] {
            let status = registration.status(true, || panic!("unexpected COM call"));
            assert_eq!(status.state, Install::RegistrationBroken);
            assert!(!status.using_tsf_backend);
        }
        let absent = Registration {
            native_dll: None,
            libraries_present: false,
            speech: false,
            capabilities: false,
            legacy_keyboard: false,
            user_override: false,
            any_entry: false,
        };
        assert_eq!(
            absent.status(true, || unreachable!()).state,
            Install::NotInstalled
        );
    }

    #[test]
    fn installed_is_distinct_from_available_and_requested() {
        for requested in [false, true] {
            for enabled in [Ok(false), Ok(true), Err("COM".into())] {
                let expected = requested && enabled == Ok(true);
                let actual = installed().status(requested, || enabled);
                assert_eq!(actual.state, Install::Installed);
                assert_eq!(actual.using_tsf_backend, expected);
            }
        }
    }

    #[test]
    fn verify_both_transitions_and_never_write_on_noop_or_failed_read() {
        for desired in [false, true] {
            set_verified(desired, || Ok(desired), |_| unreachable!()).unwrap();
            assert!(set_verified(desired, || Err("read".into()), |_| unreachable!()).is_err());
            let mut reads = [Ok(!desired), Ok(desired)].into_iter();
            let mut writes = vec![];
            set_verified(
                desired,
                || reads.next().unwrap(),
                |v| {
                    writes.push(v);
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(writes, [desired]);
            assert_eq!(reads.len(), 0);
        }
    }

    #[test]
    fn verification_failure_restores_previous_state_and_checks_it() {
        let mut reads = [Ok(false), Err("offline".into()), Ok(false)].into_iter();
        let mut writes = vec![];
        let result = set_verified(
            true,
            || reads.next().unwrap(),
            |v| {
                writes.push(v);
                Ok(())
            },
        );
        assert_eq!(result, Err("offline".into()));
        assert_eq!(writes, [true, false]);
        assert_eq!(reads.len(), 0);

        let mut writes = vec![];
        assert!(set_verified(
            true,
            || Ok(false),
            |v| {
                writes.push(v);
                Ok(())
            }
        )
        .is_err());
        assert_eq!(writes, [true]);
        assert!(set_verified(false, || Ok(true), |_| Err("write".into())).is_err());
    }
}
