pub fn open_external_url(url: &str) -> Result<(), String> {
    openless_tauri_shared::external_url::open_external_url(url, platform_open_external_url)
}

fn platform_open_external_url(_url: &str) -> Result<(), String> {
    Err("native external URL fallback is only wired on Android".to_string())
}
