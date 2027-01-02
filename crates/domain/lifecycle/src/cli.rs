use openless_lifecycle_contract::{CliIntent, InstanceControl, InstanceRole, PlatformError};

/// Takes the full argument vector, including the program name.
pub fn parse_cli(argv: &[impl AsRef<str>]) -> Result<CliIntent, PlatformError> {
    for arg in argv.iter().skip(1) {
        return Ok(match arg.as_ref() {
            "--show-main" => CliIntent::ShowMain,
            "--open-settings" => CliIntent::OpenSettings,
            "--start-dictation" => CliIntent::StartDictation,
            "--stop-dictation" => CliIntent::StopDictation,
            "--cancel-dictation" | "--cancel" => CliIntent::CancelDictation,
            "--quit" => CliIntent::Quit,
            // The frozen handoff contract cannot represent state-dependent toggles.
            "--toggle-dictation" | "--toggle-qa" => return Err(PlatformError::Unsupported),
            _ => continue,
        });
    }
    Ok(CliIntent::ShowMain)
}

/// Only the owner executes locally. The instance adapter delivers forwarded actions.
pub async fn dispatch_cli(
    instance: &dyn InstanceControl,
    argv: &[impl AsRef<str>],
) -> Result<Option<CliIntent>, PlatformError> {
    let intent = parse_cli(argv)?;
    match instance.claim_or_forward(intent).await? {
        InstanceRole::Primary => Ok(Some(intent)),
        InstanceRole::Forwarded => Ok(None),
    }
}
