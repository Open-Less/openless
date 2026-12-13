use openless_desktop_bridge::typography::{parse, Typography};
use std::path::Path;

pub(super) use openless_desktop_bridge::typography::get;

pub(super) fn set(dir: &Path, value: &serde_json::Value) -> Result<Typography, String> {
    let prefs = parse(&serde_json::to_vec(value).map_err(|e| e.to_string())?)?;
    openless_linux_host::atomic_save(
        &dir.join("typography.json"),
        &serde_json::to_vec(&prefs).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    Ok(prefs)
}
