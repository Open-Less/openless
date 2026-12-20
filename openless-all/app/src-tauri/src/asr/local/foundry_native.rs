

pub fn normalize_runtime_source_str(value: &str) -> String {
    match value.trim() {
        "nuget" => "nuget".into(),
        "ort-nightly" => "ort-nightly".into(),
        _ => "auto".into(),
    }
}
