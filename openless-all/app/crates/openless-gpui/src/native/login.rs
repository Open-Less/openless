//! Query and change only this installation's login item.
#[cfg(target_os = "macos")]
pub fn configure(enabled: Option<bool>) -> anyhow::Result<bool> {
    extern "C" {
        fn openless_login_item(identity: *const std::ffi::c_char, requested: i32) -> i32;
    }
    let bundle = std::ffi::CString::new(crate::INSTALL_ID)?;
    // SAFETY: the Objective-C bridge borrows the validated bundle identifier for this call.
    match unsafe { openless_login_item(bundle.as_ptr(), enabled.map(i32::from).unwrap_or(-1)) } {
        1 => Ok(true),
        0 => Ok(false),
        -3 => anyhow::bail!(
            "Allow {} in System Settings → General → Login Items",
            crate::INSTALL_DIRECTORY
        ),
        -2 => anyhow::bail!(
            "macOS could not update the login item for {}",
            crate::INSTALL_DIRECTORY
        ),
        _ => anyhow::bail!(
            "Launch at login requires the installed {} application",
            crate::INSTALL_DIRECTORY
        ),
    }
}

#[cfg(windows)]
pub fn configure(enabled: Option<bool>) -> anyhow::Result<bool> {
    use winreg::{
        enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE},
        RegKey,
    };
    let current_user = RegKey::predef(HKEY_CURRENT_USER);
    let path = r"Software\Microsoft\Windows\CurrentVersion\Run";
    let run = match enabled {
        Some(true) => current_user.create_subkey(path)?.0,
        _ => {
            let flags = if enabled.is_some() {
                KEY_READ | KEY_SET_VALUE
            } else {
                KEY_READ
            };
            match current_user.open_subkey_with_flags(path, flags) {
                Ok(key) => key,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                Err(error) => return Err(error.into()),
            }
        }
    };
    let id = crate::INSTALL_ID;
    match enabled {
        Some(true) => {
            let command = format!("\"{}\" --autostart", std::env::current_exe()?.display());
            run.set_value(id, &command)?;
        }
        Some(false) => match run.delete_value(id) {
            Ok(()) => (),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.into()),
        },
        None => (),
    }
    match run.get_value::<String, _>(id) {
        Ok(value) => Ok(!value.is_empty()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

pub fn permission_recovery_required() -> bool {
    use openless_core::PermissionState::{Denied, Restricted};
    matches!(
        crate::permissions::check_accessibility(),
        Denied | Restricted
    ) || matches!(crate::permissions::check_microphone(), Denied | Restricted)
}
