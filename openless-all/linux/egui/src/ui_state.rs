//! Persistence of Linux-UI surface state stored separately from Core preferences.

use std::path::PathBuf;

use crate::desktop::atomic_save;
use crate::i18n::LocalePref;

const STATE_FILE: &str = "linux-ui-state.json";

#[derive(Debug)]
pub enum UiStateError {
    Io {
        operation: &'static str,
        source: std::io::Error,
    },
    Json(String),
}

impl std::fmt::Display for UiStateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io { operation, source } => write!(f, "{operation}: {source}"),
            Self::Json(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for UiStateError {}

fn io_error(operation: &'static str, source: std::io::Error) -> UiStateError {
    UiStateError::Io { operation, source }
}

/// Returns the application data directory (`XDG_DATA_HOME` or `~/.local/share`).
pub fn ui_state_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    Some(base.join("OpenLess"))
}

pub fn ui_state_path() -> Option<PathBuf> {
    ui_state_dir().map(|dir| dir.join(STATE_FILE))
}

/// Reads the persisted locale preference, defaulting to `LocalePref::System`.
pub fn load_locale_pref() -> LocalePref {
    let Some(path) = ui_state_path() else {
        return LocalePref::System;
    };
    let raw = match std::fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(_) => return LocalePref::System,
    };
    let value = match serde_json::from_str::<serde_json::Value>(&raw) {
        Ok(value) => value,
        Err(_) => return LocalePref::System,
    };
    match value.get("locale").and_then(serde_json::Value::as_str) {
        Some(tag) => LocalePref::from_tag(tag),
        None => LocalePref::System,
    }
}

/// Atomically persists the locale preference.
pub fn save_locale_pref(pref: LocalePref) -> Result<(), UiStateError> {
    write_state_value("locale", serde_json::Value::String(pref.to_tag()))
}

/// Reads the state document as a JSON object, defaulting to an empty map.
fn read_state_object() -> serde_json::Map<String, serde_json::Value> {
    let Some(path) = ui_state_path() else {
        return serde_json::Map::new();
    };
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return serde_json::Map::new();
    };
    match serde_json::from_str::<serde_json::Value>(&raw) {
        Ok(serde_json::Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    }
}

/// Merge one key into the state document, leaving every other key intact.
fn write_state_value(key: &str, value: serde_json::Value) -> Result<(), UiStateError> {
    let Some(dir) = ui_state_dir() else {
        return Err(io_error(
            "resolve ui-state directory",
            std::io::Error::new(std::io::ErrorKind::NotFound, "HOME is unavailable"),
        ));
    };
    let Some(path) = ui_state_path() else {
        return Err(io_error(
            "resolve ui-state path",
            std::io::Error::new(std::io::ErrorKind::NotFound, "HOME is unavailable"),
        ));
    };
    std::fs::create_dir_all(&dir).map_err(|error| io_error("create ui-state directory", error))?;
    let mut document = read_state_object();
    document.insert(key.to_string(), value);
    let bytes = serde_json::to_vec_pretty(&serde_json::Value::Object(document))
        .map_err(|error| UiStateError::Json(error.to_string()))?;
    atomic_save(&path, &bytes)
        .map(|_| ())
        .map_err(|error| match error {
            crate::desktop::DesktopError::InvalidInput(message) => UiStateError::Json(message),
            crate::desktop::DesktopError::Io { operation, source } => {
                UiStateError::Io { operation, source }
            }
            other => UiStateError::Json(other.to_string()),
        })
}

/// Reads persisted reading typography, falling back to defaults.
pub fn load_typography() -> crate::typography::Typography {
    use crate::typography::{ContentWidth, FontScale, Typography, UiFont};
    let document = read_state_object();
    let read = |key: &str| document.get(key).and_then(serde_json::Value::as_str);
    Typography {
        font: read("font_family")
            .and_then(UiFont::from_tag)
            .unwrap_or_default(),
        scale: read("font_scale")
            .and_then(FontScale::from_tag)
            .unwrap_or_default(),
        width: read("content_width")
            .and_then(ContentWidth::from_tag)
            .unwrap_or_default(),
    }
}

pub fn save_typography(typography: crate::typography::Typography) -> Result<(), UiStateError> {
    write_state_values(&[
        (
            "font_family",
            serde_json::Value::String(typography.font.tag().to_string()),
        ),
        (
            "font_scale",
            serde_json::Value::String(typography.scale.tag().to_string()),
        ),
        (
            "content_width",
            serde_json::Value::String(typography.width.tag().to_string()),
        ),
    ])
}

/// Merge several keys in one atomic write (one temp file + one rename).
fn write_state_values(entries: &[(&str, serde_json::Value)]) -> Result<(), UiStateError> {
    let Some(dir) = ui_state_dir() else {
        return Err(io_error(
            "resolve ui-state directory",
            std::io::Error::new(std::io::ErrorKind::NotFound, "HOME is unavailable"),
        ));
    };
    let Some(path) = ui_state_path() else {
        return Err(io_error(
            "resolve ui-state path",
            std::io::Error::new(std::io::ErrorKind::NotFound, "HOME is unavailable"),
        ));
    };
    std::fs::create_dir_all(&dir).map_err(|error| io_error("create ui-state directory", error))?;
    let mut document = read_state_object();
    for (key, value) in entries {
        document.insert((*key).to_string(), value.clone());
    }
    let bytes = serde_json::to_vec_pretty(&serde_json::Value::Object(document))
        .map_err(|error| UiStateError::Json(error.to_string()))?;
    atomic_save(&path, &bytes)
        .map(|_| ())
        .map_err(|error| match error {
            crate::desktop::DesktopError::InvalidInput(message) => UiStateError::Json(message),
            crate::desktop::DesktopError::Io { operation, source } => {
                UiStateError::Io { operation, source }
            }
            other => UiStateError::Json(other.to_string()),
        })
}

/// Returns whether the Quick Note shortcut card is hidden.
pub fn load_quick_note_shortcut_hidden() -> bool {
    read_state_object()
        .get("quick_note_shortcut_hidden")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

pub fn save_quick_note_shortcut_hidden(hidden: bool) -> Result<(), UiStateError> {
    write_state_value(
        "quick_note_shortcut_hidden",
        serde_json::Value::Bool(hidden),
    )
}

/// Reads the learned capsule warmup duration in milliseconds.
pub fn load_capsule_warmup_ms() -> f32 {
    let stored = read_state_object()
        .get("capsule_warmup_ms")
        .and_then(serde_json::Value::as_f64);
    match stored {
        Some(value) if value.is_finite() => (value as f32).clamp(
            crate::siri_wgpu::MIN_WARMUP_MS,
            crate::siri_wgpu::MAX_WARMUP_MS,
        ),
        _ => crate::siri_wgpu::DEFAULT_WARMUP_MS,
    }
}

/// Updates and persists the EMA capsule warmup duration from `observed_ms`.
pub fn learn_capsule_warmup_ms(observed_ms: f32) -> Option<f32> {
    if !observed_ms.is_finite() || !(20.0..=3000.0).contains(&observed_ms) {
        return None;
    }
    let previous = load_capsule_warmup_ms();
    let next = (previous * 0.7 + observed_ms * 0.3).clamp(
        crate::siri_wgpu::MIN_WARMUP_MS,
        crate::siri_wgpu::MAX_WARMUP_MS,
    );
    let _ = save_capsule_warmup_ms(next);
    Some(next)
}

pub fn save_capsule_warmup_ms(warmup_ms: f32) -> Result<(), UiStateError> {
    write_state_value(
        "capsule_warmup_ms",
        serde_json::Value::from(f64::from(warmup_ms)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
    use std::sync::{Mutex, OnceLock};

    fn test_lock() -> &'static Mutex<()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
    }

    fn with_tmp_state(run: impl FnOnce(PathBuf)) {
        let _guard = test_lock()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir =
            std::env::temp_dir().join(format!("openless-ui-state-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let previous = std::env::var_os("XDG_DATA_HOME");
        std::env::set_var("XDG_DATA_HOME", &dir);
        run(dir.clone());
        if let Some(value) = previous {
            std::env::set_var("XDG_DATA_HOME", value);
        } else {
            std::env::remove_var("XDG_DATA_HOME");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn absent_state_resolves_to_follow_system() {
        with_tmp_state(|dir| {
            assert_eq!(load_locale_pref(), LocalePref::System);
            std::fs::remove_dir_all(&dir).ok();
        });
    }

    #[test]
    fn locale_preference_persists_and_roundtrips_across_reload() {
        with_tmp_state(|_dir| {
            save_locale_pref(LocalePref::Lang(Lang::ZhTw)).unwrap();
            assert_eq!(load_locale_pref(), LocalePref::Lang(Lang::ZhTw));
            save_locale_pref(LocalePref::System).unwrap();
            assert_eq!(load_locale_pref(), LocalePref::System);
            save_locale_pref(LocalePref::Lang(Lang::Ko)).unwrap();
            assert_eq!(load_locale_pref(), LocalePref::Lang(Lang::Ko));
        });
    }

    #[test]
    fn quick_note_shortcut_visibility_roundtrips_without_clobbering_locale() {
        with_tmp_state(|_dir| {
            assert!(!load_quick_note_shortcut_hidden());
            save_locale_pref(LocalePref::Lang(Lang::Ja)).unwrap();
            save_quick_note_shortcut_hidden(true).unwrap();
            assert!(load_quick_note_shortcut_hidden());
            assert_eq!(load_locale_pref(), LocalePref::Lang(Lang::Ja));
            save_quick_note_shortcut_hidden(false).unwrap();
            assert!(!load_quick_note_shortcut_hidden());
            assert_eq!(load_locale_pref(), LocalePref::Lang(Lang::Ja));
        });
    }

    #[test]
    fn corrupt_state_file_degrades_to_follow_system() {
        with_tmp_state(|_dir| {
            let path = ui_state_path().unwrap();
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "{ not json").unwrap();
            assert_eq!(load_locale_pref(), LocalePref::System);
            save_locale_pref(LocalePref::Lang(Lang::Ja)).unwrap();
            assert_eq!(load_locale_pref(), LocalePref::Lang(Lang::Ja));
        });
    }

    #[test]
    fn capsule_warmup_defaults_and_learns_a_bounded_average() {
        with_tmp_state(|_dir| {
            assert_eq!(
                load_capsule_warmup_ms(),
                crate::siri_wgpu::DEFAULT_WARMUP_MS
            );
            save_capsule_warmup_ms(9_999.0).unwrap();
            assert_eq!(load_capsule_warmup_ms(), crate::siri_wgpu::MAX_WARMUP_MS);
            save_capsule_warmup_ms(1.0).unwrap();
            assert_eq!(load_capsule_warmup_ms(), crate::siri_wgpu::MIN_WARMUP_MS);
        });
    }

    #[test]
    fn capsule_warmup_learning_moves_towards_the_observation() {
        with_tmp_state(|_dir| {
            assert_eq!(learn_capsule_warmup_ms(5.0), None);
            assert_eq!(learn_capsule_warmup_ms(9_000.0), None);
            assert_eq!(learn_capsule_warmup_ms(f32::NAN), None);
            let learned = learn_capsule_warmup_ms(500.0).expect("sample is plausible");
            assert!((learned - 255.0).abs() < 0.01, "{learned}");
            assert!((load_capsule_warmup_ms() - 255.0).abs() < 0.01);
            let mut value = learned;
            for _ in 0..40 {
                value = learn_capsule_warmup_ms(25.0).expect("sample is plausible");
            }
            assert!(
                (value - crate::siri_wgpu::MIN_WARMUP_MS).abs() < 0.01,
                "{value}"
            );
        });
    }
}
