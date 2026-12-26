pub fn open_external_url(
    url: &str,
    open: impl FnOnce(&str) -> Result<(), String>,
) -> Result<(), String> {
    let parsed = url::Url::parse(url).map_err(|error| format!("invalid URL: {error}"))?;
    match parsed.scheme() {
        "http" | "https" => {}
        scheme => return Err(format!("unsupported URL scheme: {scheme}")),
    }

    open(parsed.as_str())
}

/// Only reveal an absolute path selected by a local save dialog.
pub fn reveal_file(path: &std::path::Path) -> std::io::Result<()> {
    use std::process::Command;
    if !path.is_absolute() {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    #[cfg(target_os = "macos")]
    let child = Command::new("open").arg("-R").arg(path).spawn()?;
    #[cfg(windows)]
    let child = Command::new("explorer")
        .arg(format!("/select,{}", path.display()))
        .spawn()?;
    #[cfg(not(any(windows, target_os = "macos")))]
    let child = Command::new("xdg-open")
        .arg(path.parent().unwrap_or(path))
        .spawn()?;

    std::thread::Builder::new()
        .name("openless-reveal".into())
        .spawn(move || {
            let _ = child.wait_with_output();
        })?;
    Ok(())
}
