use log::{Level, LevelFilter, Log, Metadata, Record};
use parking_lot::Mutex;
use std::{collections::VecDeque, io::Write, path::Path, sync::OnceLock};

#[cfg(any(windows, test))]
mod pipe;

const LIMIT: usize = 320;
struct Diagnostics {
    terminal: env_logger::Logger,
    recent: Mutex<VecDeque<String>>,
}
static LOGGER: OnceLock<Diagnostics> = OnceLock::new();
impl Log for Diagnostics {
    fn enabled(&self, meta: &Metadata<'_>) -> bool {
        meta.level() <= Level::Warn || self.terminal.enabled(meta)
    }
    fn log(&self, r: &Record<'_>) {
        if r.level() <= Level::Warn {
            let mut queue = self.recent.lock();
            if queue.len() >= LIMIT {
                queue.pop_front();
            }
            queue.push_back(format!(
                "{} {} {} {}",
                openless_core::timestamps::now_utc_text(),
                r.level(),
                r.module_path().unwrap_or("native"),
                r.line().unwrap_or_default()
            ));
        }
        self.terminal.log(r);
    }
    fn flush(&self) {
        self.terminal.flush()
    }
}
pub fn init() -> anyhow::Result<()> {
    let logger = LOGGER.get_or_init(|| Diagnostics {
        terminal: {
            let mut builder = env_logger::Builder::from_default_env();
            #[cfg(windows)]
            pipe::configure(&mut builder);
            builder.build()
        },
        recent: Default::default(),
    });
    log::set_logger(logger).map_err(|e| anyhow::anyhow!("{e}"))?;
    log::set_max_level(logger.terminal.filter().max(LevelFilter::Warn));
    Ok(())
}
pub fn export(path: &Path) -> anyhow::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Invalid log destination"))?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    writeln!(
        file,
        "OpenLess {} · {} · {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    )?;
    writeln!(file, "Startup (µs) {:?}", openless_core::startup::times())?;
    #[cfg(windows)]
    if let Some(skipped) = pipe::dropped() {
        writeln!(file, "Stderr pipe skipped {skipped} log records")?;
    }
    if let Some(logger) = LOGGER.get() {
        let snapshot = logger.recent.lock().clone();
        for entry in snapshot {
            writeln!(file, "{entry}")?;
        }
    }
    file.as_file_mut().sync_all()?;
    file.persist(path)?;
    Ok(())
}
