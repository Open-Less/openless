use std::sync::OnceLock;

static SOURCE_COMMIT: OnceLock<&'static str> = OnceLock::new();

/// The executable supplies its embedded source ID before starting the host.
pub fn initialize(value: Option<&'static str>) {
    if let Some(id) = value.filter(|v| v.len() == 40 && v.bytes().all(|b| b.is_ascii_hexdigit())) {
        let _ = SOURCE_COMMIT.set(id);
    }
}

pub fn build_id() -> &'static str {
    SOURCE_COMMIT.get().copied().unwrap_or("unbound")
}
