//! Two-phase native selection write with preflight and post-submit identity confirmation.

pub(crate) fn replace<E>(
    preflight: impl FnOnce() -> Result<(), String>,
    selection_current: impl FnOnce() -> bool,
    identity_current: impl Fn() -> bool,
    submit: impl FnOnce() -> Result<(), E>,
    confirm: impl FnOnce() -> Result<bool, E>,
) -> Result<(), String> {
    preflight()?;
    if !selection_current() {
        return Err("selectionPolishTargetUnavailable".into());
    }
    submit_and_confirm(identity_current, submit, confirm)
}

pub(crate) fn submit_and_confirm<E>(
    identity_current: impl Fn() -> bool,
    submit: impl FnOnce() -> Result<(), E>,
    confirm: impl FnOnce() -> Result<bool, E>,
) -> Result<(), String> {
    submit().map_err(|_| "selectionPolishWriteUnconfirmed".to_string())?;
    if !identity_current() {
        return Err("selectionPolishWriteUnconfirmed".into());
    }
    match confirm() {
        Ok(true) if identity_current() => Ok(()),
        Ok(true) => Err("selectionPolishWriteUnconfirmed".into()),
        Ok(false) | Err(_) => Err("selectionPolishWriteUnconfirmed".into()),
    }
}
