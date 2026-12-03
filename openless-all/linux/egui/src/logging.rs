//! Linux egui 共享文件日志后端（轮转 + 按模块级别过滤）。

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static ACTIVE_FILTER: OnceLock<FilterSpec> = OnceLock::new();

const ROTATE_LIMIT_BYTES: u64 = 2 * 1024 * 1024;
const ROTATE_KEEP: usize = 3;
const DEFAULT_LEVEL: log::LevelFilter = log::LevelFilter::Info;
const LEVEL_FILE_NAME: &str = "level";

pub fn log_path(data_dir: &Path) -> PathBuf {
    data_dir.join("logs").join("openless.log")
}

const ENV_KEYS: [&str; 2] = ["OPENLESS_LOG", "RUST_LOG"];

pub fn init_file_logger(data_dir: &Path) -> Result<PathBuf, String> {
    use simplelog::{ColorChoice, SharedLogger, TermLogger, TerminalMode, WriteLogger};

    let path = log_path(data_dir);
    let parent = path.parent().ok_or("log path has no parent")?;
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let rotated = if is_ui_client_process() {
        false
    } else {
        rotate_if_needed(&path).map_err(|error| error.to_string())?
    };
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|error| error.to_string())?;

    let filter = FilterSpec::resolve(data_dir);
    let config = base_config();
    let sinks: Vec<Box<dyn SharedLogger>> = vec![
        TermLogger::new(
            log::LevelFilter::Trace,
            config.clone(),
            TerminalMode::Mixed,
            ColorChoice::Auto,
        ),
        WriteLogger::new(log::LevelFilter::Trace, config, file),
    ];

    let logger = FilteredLogger {
        sinks,
        spec: filter.clone(),
    };
    log::set_boxed_logger(Box::new(logger)).map_err(|error| error.to_string())?;
    log::set_max_level(filter.max_level());
    let description = filter.describe();
    let _ = ACTIVE_FILTER.set(filter);

    log::info!(
        "Linux egui logger ready: level={description} rotated={rotated} path={}",
        path.display()
    );
    Ok(path)
}

fn base_config() -> simplelog::Config {
    use simplelog::{ConfigBuilder, LevelFilter, ThreadLogMode};
    let mut builder = ConfigBuilder::new();
    builder.set_time_format_rfc3339();
    builder.set_target_level(LevelFilter::Error);
    builder.set_thread_level(LevelFilter::Debug);
    builder.set_thread_mode(ThreadLogMode::Names);
    builder.set_location_level(LevelFilter::Debug);
    let _ = builder.set_time_offset_to_local();
    builder.build()
}

/// 日志过滤规则：一个默认级别 + 若干 `模块前缀=级别` 覆盖。
#[derive(Clone)]
struct FilterSpec {
    default: log::LevelFilter,
    overrides: Vec<(String, log::LevelFilter)>,
}

impl FilterSpec {
    fn resolve(data_dir: &Path) -> Self {
        for key in ENV_KEYS {
            if let Ok(value) = std::env::var(key) {
                return Self::parse(&value).unwrap_or(Self {
                    default: DEFAULT_LEVEL,
                    overrides: Vec::new(),
                });
            }
        }
        if let Some(level) = read_log_level(data_dir) {
            return Self {
                default: level,
                overrides: Vec::new(),
            };
        }
        Self {
            default: DEFAULT_LEVEL,
            overrides: Vec::new(),
        }
    }

    /// 解析 `OPENLESS_LOG` 过滤规则字符串。
    fn parse(value: &str) -> Option<Self> {
        let mut default = None;
        let mut overrides = Vec::new();
        for piece in value.split(',') {
            let piece = piece.trim();
            if piece.is_empty() {
                continue;
            }
            let (target, level) = match piece.split_once('=') {
                Some((target, level)) => (Some(target.trim()), level.trim()),
                None => (None, piece),
            };
            let level = parse_level(level)?;
            match target {
                Some(target) if !target.is_empty() && target != "*" => {
                    overrides.push((target.to_string(), level));
                }
                _ => default = Some(level),
            }
        }
        Some(Self {
            default: default.unwrap_or(DEFAULT_LEVEL),
            overrides,
        })
    }

    fn level_for(&self, target: &str) -> log::LevelFilter {
        let mut best: Option<(usize, log::LevelFilter)> = None;
        for (prefix, level) in &self.overrides {
            if target == prefix || target.starts_with(&format!("{prefix}::")) {
                let len = prefix.len();
                if best.is_none_or(|(best_len, _)| len >= best_len) {
                    best = Some((len, *level));
                }
            }
        }
        best.map(|(_, level)| level).unwrap_or(self.default)
    }

    fn max_level(&self) -> log::LevelFilter {
        self.overrides
            .iter()
            .map(|(_, level)| *level)
            .chain(std::iter::once(self.default))
            .max()
            .unwrap_or(DEFAULT_LEVEL)
    }

    fn describe(&self) -> String {
        let overrides = self
            .overrides
            .iter()
            .map(|(target, level)| format!("{target}={}", level_label(*level)))
            .collect::<Vec<_>>();
        if overrides.is_empty() {
            level_label(self.default).to_string()
        } else {
            format!("{} ({})", level_label(self.default), overrides.join(","))
        }
    }
}

fn parse_level(value: &str) -> Option<log::LevelFilter> {
    match value.trim().to_ascii_lowercase().as_str() {
        "off" => Some(log::LevelFilter::Off),
        "error" => Some(log::LevelFilter::Error),
        "warn" | "warning" => Some(log::LevelFilter::Warn),
        "info" => Some(log::LevelFilter::Info),
        "debug" => Some(log::LevelFilter::Debug),
        "trace" => Some(log::LevelFilter::Trace),
        _ => None,
    }
}

pub fn read_log_level(data_dir: &Path) -> Option<log::LevelFilter> {
    let path = data_dir.join("logs").join(LEVEL_FILE_NAME);
    let raw = std::fs::read_to_string(path).ok()?;
    parse_level(raw.trim())
}

pub fn write_log_level(data_dir: &Path, level: &str) -> std::io::Result<log::LevelFilter> {
    let Some(parsed) = parse_level(level) else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("unknown log level: {level}"),
        ));
    };
    let dir = data_dir.join("logs");
    std::fs::create_dir_all(&dir)?;
    crate::atomic_save(&dir.join(LEVEL_FILE_NAME), level_name(parsed).as_bytes())
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    Ok(parsed)
}

pub fn level_name(level: log::LevelFilter) -> &'static str {
    level_label(level)
}

fn level_label(level: log::LevelFilter) -> &'static str {
    match level {
        log::LevelFilter::Off => "off",
        log::LevelFilter::Error => "error",
        log::LevelFilter::Warn => "warn",
        log::LevelFilter::Info => "info",
        log::LevelFilter::Debug => "debug",
        log::LevelFilter::Trace => "trace",
    }
}

/// 在所有 sink 前套一层按模块级别过滤的 `FilterSpec`。
struct FilteredLogger {
    sinks: Vec<Box<dyn simplelog::SharedLogger>>,
    spec: FilterSpec,
}

impl log::Log for FilteredLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= self.spec.level_for(metadata.target())
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        for sink in &self.sinks {
            sink.log(record);
        }
    }

    fn flush(&self) {
        for sink in &self.sinks {
            sink.flush();
        }
    }
}

fn is_ui_client_process() -> bool {
    std::env::args().any(|arg| arg == "--ui-client")
}

/// 轮转日志文件（`.log` → `.1` … `.ROTATE_KEEP`）。
fn rotate_if_needed(path: &Path) -> std::io::Result<bool> {
    let Ok(metadata) = std::fs::metadata(path) else {
        return Ok(false);
    };
    if metadata.len() <= ROTATE_LIMIT_BYTES {
        return Ok(false);
    }
    let archive = |index: usize| path.with_file_name(format!("openless.log.{index}"));
    match std::fs::remove_file(archive(ROTATE_KEEP)) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    for index in (1..ROTATE_KEEP).rev() {
        match std::fs::rename(archive(index), archive(index + 1)) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    std::fs::rename(path, archive(1))?;
    Ok(true)
}

/// 按时间正序拼接轮转历史与当前日志并导出到目标文件。
pub fn export_error_logs(data_dir: &Path, destination: &Path) -> Result<(), crate::DesktopError> {
    let current = log_path(data_dir);
    let mut out = String::new();
    out.push_str("# OpenLess Linux diagnostics\n");
    out.push_str(&format!("version: {}\n", env!("OPENLESS_APP_VERSION")));
    out.push_str(&format!(
        "os: {} {}\n",
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    out.push_str(&format!(
        "level: {}\n",
        ACTIVE_FILTER
            .get()
            .map(FilterSpec::describe)
            .unwrap_or_else(|| "unknown (logger not initialized)".to_string())
    ));
    out.push_str(&format!(
        "exported_at: {}\n\n",
        time::OffsetDateTime::now_local()
            .unwrap_or_else(|_| time::OffsetDateTime::now_utc())
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_default()
    ));

    let mut exported = 0usize;
    for index in (1..=ROTATE_KEEP).rev() {
        let path = current.with_file_name(format!("openless.log.{index}"));
        if append_log_section(&mut out, &path, &format!("openless.log.{index}"))? {
            exported += 1;
        }
    }
    if append_log_section(&mut out, &current, "openless.log")? {
        exported += 1;
    }
    if exported == 0 {
        return Err(crate::DesktopError::Io {
            operation: "read error log",
            source: std::io::Error::new(std::io::ErrorKind::NotFound, "no log file yet"),
        });
    }
    crate::atomic_save(destination, out.as_bytes()).map(|_| ())
}

fn append_log_section(
    out: &mut String,
    path: &Path,
    label: &str,
) -> Result<bool, crate::DesktopError> {
    match std::fs::read(path) {
        Ok(bytes) => {
            out.push_str(&format!("===== {label} =====\n"));
            out.push_str(&String::from_utf8_lossy(&bytes));
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push('\n');
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(crate::DesktopError::Io {
            operation: "read error log",
            source,
        }),
    }
}

pub fn export_error_log(source: &Path, destination: &Path) -> Result<(), crate::DesktopError> {
    let bytes = std::fs::read(source).map_err(|source| crate::DesktopError::Io {
        operation: "read error log",
        source,
    })?;
    crate::atomic_save(destination, &bytes).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_in_child(name: &str) -> bool {
        const CHILD_ENV: &str = "OPENLESS_LOG_TEST_CHILD";
        if std::env::var(CHILD_ENV).as_deref() == Ok(name) {
            return false;
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                &format!("logging::tests::{name}"),
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD_ENV, name)
            .env_remove("OPENLESS_LOG_RESTART_ROOT")
            .env_remove("OPENLESS_LOG")
            .env_remove("RUST_LOG")
            .output()
            .expect("launch isolated logging regression");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "isolated logging regression failed: {}\n{stdout}\n{stderr}",
            output.status
        );
        assert!(
            stdout.contains("test result: ok. 1 passed; 0 failed"),
            "{stdout}"
        );
        true
    }

    fn temp_dir() -> PathBuf {
        let root = std::env::temp_dir().join(format!("openless-log-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("logs")).unwrap();
        root
    }

    #[test]
    fn resolves_configuration_in_priority_order() {
        if run_in_child("resolves_configuration_in_priority_order") {
            return;
        }
        let cases = [
            (None, None, None, "info"),
            (None, None, Some("debug"), "debug"),
            (None, None, Some("loud"), "info"),
            (Some("debug"), Some("off"), Some("trace"), "debug"),
            (
                Some("debug,openless_core=loud"),
                Some("off"),
                Some("off"),
                "info",
            ),
            (Some("loud"), None, Some("off"), "info"),
            (None, Some("loud"), Some("off"), "info"),
            (None, Some("debug"), Some("off"), "debug"),
            (Some("off"), Some("debug"), Some("trace"), "off"),
            (None, Some("off"), Some("debug"), "off"),
            (Some(""), Some("off"), Some("debug"), "info"),
        ];
        for (openless, rust, saved, expected) in cases {
            let root = temp_dir();
            for (key, value) in [("OPENLESS_LOG", openless), ("RUST_LOG", rust)] {
                match value {
                    Some(value) => std::env::set_var(key, value),
                    None => std::env::remove_var(key),
                }
            }
            if let Some(saved) = saved {
                std::fs::write(root.join("logs/level"), saved).unwrap();
            }
            assert_eq!(
                FilterSpec::resolve(&root).describe(),
                expected,
                "OPENLESS_LOG={openless:?}, RUST_LOG={rust:?}, saved={saved:?}"
            );
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    fn exported_text(root: &Path) -> String {
        log::logger().flush();
        let destination = root.join("diagnostics.log");
        export_error_logs(root, &destination).unwrap();
        std::fs::read_to_string(destination).unwrap()
    }

    #[test]
    fn exports_the_active_rust_log_filter() {
        if run_in_child("exports_the_active_rust_log_filter") {
            return;
        }
        let root = temp_dir();
        write_log_level(&root, "off").unwrap();
        std::env::set_var("RUST_LOG", "debug");
        init_file_logger(&root).unwrap();
        log::debug!("rust-log-debug-probe");
        let text = exported_text(&root);
        assert!(text.lines().any(|line| line == "level: debug"), "{text}");
        assert!(text.contains("rust-log-debug-probe"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn exports_module_overrides_and_filters_their_boundaries() {
        if run_in_child("exports_module_overrides_and_filters_their_boundaries") {
            return;
        }
        let root = temp_dir();
        std::env::set_var(
            "OPENLESS_LOG",
            "info,openless_core=debug,openless_core::asr=warn",
        );
        init_file_logger(&root).unwrap();
        log::debug!(target: "openless_core::api", "core-debug-probe");
        log::debug!(target: "openless_core::asr", "asr-debug-probe");
        log::debug!(target: "openless_core_extra", "lookalike-debug-probe");
        log::warn!(target: "openless_core::asr", "asr-warn-probe");
        let text = exported_text(&root);
        assert!(
            text.lines()
                .any(|line| line == "level: info (openless_core=debug,openless_core::asr=warn)"),
            "{text}"
        );
        assert!(text.contains("core-debug-probe"));
        assert!(text.contains("asr-warn-probe"));
        assert!(!text.contains("asr-debug-probe"));
        assert!(!text.contains("lookalike-debug-probe"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn exports_the_active_level_until_restart() {
        const NAME: &str = "exports_the_active_level_until_restart";
        const ROOT_ENV: &str = "OPENLESS_LOG_RESTART_ROOT";
        if run_in_child(NAME) {
            return;
        }
        if let Some(root) = std::env::var_os(ROOT_ENV) {
            let root = PathBuf::from(root);
            init_file_logger(&root).unwrap();
            log::debug!("restarted-debug-probe");
            let text = exported_text(&root);
            assert!(text.lines().any(|line| line == "level: debug"), "{text}");
            assert!(text.contains("restarted-debug-probe"));
            return;
        }
        let root = temp_dir();
        write_log_level(&root, "info").unwrap();
        init_file_logger(&root).unwrap();
        write_log_level(&root, "debug").unwrap();
        log::debug!("pending-debug-probe");
        let text = exported_text(&root);
        assert!(text.lines().any(|line| line == "level: info"), "{text}");
        assert!(!text.contains("pending-debug-probe"));
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "logging::tests::exports_the_active_level_until_restart",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("OPENLESS_LOG_TEST_CHILD", NAME)
            .env(ROOT_ENV, &root)
            .env_remove("OPENLESS_LOG")
            .env_remove("RUST_LOG")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stdout}\n{stderr}");
        assert!(
            stdout.contains("test result: ok. 1 passed; 0 failed"),
            "{stdout}"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn exports_existing_logs_without_an_initialized_logger() {
        if run_in_child("exports_existing_logs_without_an_initialized_logger") {
            return;
        }
        let root = temp_dir();
        std::fs::write(log_path(&root), "existing-log-probe\n").unwrap();
        write_log_level(&root, "debug").unwrap();
        let text = exported_text(&root);
        assert!(
            text.lines()
                .any(|line| line == "level: unknown (logger not initialized)"),
            "{text}"
        );
        assert!(text.contains("existing-log-probe"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failed_initialization_preserves_the_active_filter() {
        if run_in_child("failed_initialization_preserves_the_active_filter") {
            return;
        }
        let root = temp_dir();
        std::env::set_var("OPENLESS_LOG", "debug");
        init_file_logger(&root).unwrap();
        std::env::set_var("OPENLESS_LOG", "info");
        assert!(init_file_logger(&root).is_err());
        assert_eq!(log::max_level(), log::LevelFilter::Debug);
        log::debug!("still-debug-after-failed-init");
        let text = exported_text(&root);
        assert!(text.lines().any(|line| line == "level: debug"), "{text}");
        assert!(text.contains("still-debug-after-failed-init"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn exports_the_current_log_with_atomic_save() {
        let root = std::env::temp_dir().join(format!(
            "openless-linux-log-export-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let source = log_path(&root);
        std::fs::create_dir_all(source.parent().unwrap()).unwrap();
        std::fs::write(&source, b"diagnostic\n").unwrap();
        let destination = root.join("exported.log");

        export_error_log(&source, &destination).unwrap();

        assert_eq!(std::fs::read(destination).unwrap(), b"diagnostic\n");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn exports_every_rotated_file_with_a_header() {
        let root = std::env::temp_dir().join(format!(
            "openless-linux-log-export-all-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let logs = root.join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(logs.join("openless.log"), b"newest\n").unwrap();
        std::fs::write(logs.join("openless.log.1"), b"older\n").unwrap();
        std::fs::write(logs.join("openless.log.2"), b"oldest\n").unwrap();
        let destination = root.join("diagnostics.log");

        export_error_logs(&root, &destination).unwrap();
        let text = std::fs::read_to_string(&destination).unwrap();

        assert!(text.starts_with("# OpenLess Linux diagnostics\n"));
        assert!(text.contains("version: "));
        let oldest = text.find("oldest").unwrap();
        let older = text.find("older").unwrap();
        let newest = text.find("newest").unwrap();
        assert!(
            oldest < older && older < newest,
            "sections must be chronological"
        );
        assert!(text.contains("===== openless.log.2 ====="));

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn persists_the_level_for_the_next_start() {
        let root = std::env::temp_dir().join(format!(
            "openless-linux-log-level-{}",
            uuid::Uuid::new_v4().simple()
        ));
        assert_eq!(read_log_level(&root), None);
        assert_eq!(
            write_log_level(&root, "debug").unwrap(),
            log::LevelFilter::Debug
        );
        assert_eq!(read_log_level(&root), Some(log::LevelFilter::Debug));
        assert!(write_log_level(&root, "loud").is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parses_plain_and_per_module_levels() {
        let spec = FilterSpec::parse("debug").unwrap();
        assert_eq!(spec.level_for("openless_core"), log::LevelFilter::Debug);

        let spec = FilterSpec::parse("info,openless_core=debug").unwrap();
        assert_eq!(
            spec.level_for("openless_core::asr"),
            log::LevelFilter::Debug
        );
        assert_eq!(
            spec.level_for("openless_linux_egui"),
            log::LevelFilter::Info
        );

        let spec = FilterSpec::parse("openless_core=debug,openless_core::asr=warn").unwrap();
        assert_eq!(
            spec.level_for("openless_core::asr::volcengine"),
            log::LevelFilter::Warn
        );
        assert_eq!(
            spec.level_for("openless_core::api"),
            log::LevelFilter::Debug
        );
    }

    #[test]
    fn rejects_garbage_instead_of_silencing_everything() {
        assert!(FilterSpec::parse("loud").is_none());
    }

    #[test]
    fn rotates_into_numbered_archives_and_drops_the_oldest() {
        let root = std::env::temp_dir().join(format!(
            "openless-linux-log-rotate-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("openless.log");
        std::fs::write(&path, vec![b'x'; (ROTATE_LIMIT_BYTES + 1) as usize]).unwrap();
        std::fs::write(root.join("openless.log.1"), b"one").unwrap();
        std::fs::write(root.join("openless.log.2"), b"two").unwrap();
        std::fs::write(root.join("openless.log.3"), b"three").unwrap();

        assert!(rotate_if_needed(&path).unwrap());

        assert!(!path.exists(), "the current log must have been moved aside");
        assert_eq!(
            std::fs::read(root.join("openless.log.1")).unwrap().len(),
            (ROTATE_LIMIT_BYTES + 1) as usize
        );
        assert_eq!(std::fs::read(root.join("openless.log.2")).unwrap(), b"one");
        assert_eq!(std::fs::read(root.join("openless.log.3")).unwrap(), b"two");
        assert!(
            !root.join("openless.log.4").exists(),
            "archives beyond ROTATE_KEEP must be dropped"
        );

        std::fs::write(&path, b"small").unwrap();
        assert!(!rotate_if_needed(&path).unwrap());
        assert!(path.exists());

        std::fs::remove_dir_all(root).unwrap();
    }
}
