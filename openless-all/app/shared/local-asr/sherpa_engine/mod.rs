mod assets;
pub(crate) mod native;

use anyhow::{ensure, Context, Result};
use assets::{Asset, REPOSITORY, VERSION};
use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::LazyLock,
};
use tokio::{io::AsyncWriteExt, sync::watch};

use futures_util::future::BoxFuture;
use openless_core::{
    BackendError, BackendErrorCode, SherpaLibrary, SherpaPhase as Phase, SherpaStatus as Status,
};

pub(crate) struct Library(pub PathBuf);

impl SherpaLibrary for Library {
    fn subscribe(&self) -> watch::Receiver<Status> {
        UPDATES.subscribe()
    }

    fn inspect(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let dir = self.0.join("runtimes/sherpa-onnx").join(VERSION);
        Box::pin(async move {
            let previous = STATE.lock().status.clone();
            if !matches!(previous.phase, Phase::Idle | Phase::Ready | Phase::Removed) {
                return Ok(());
            }
            let asset = assets::current().map_err(platform_error)?;
            let valid = tokio::task::spawn_blocking(move || {
                verify_libraries(&dir, asset).is_ok()
                    || verified_bundled(asset)
            })
                .await
                .map_err(platform_error)?;
            let snapshot = {
                let mut state = STATE.lock();
                if previous.revision != state.status.revision
                    || valid == (previous.phase == Phase::Ready)
                {
                    return Ok(());
                }
                if valid {
                    state.update(Phase::Ready, asset.bytes, None)
                } else {
                    state.update(Phase::Idle, 0, None)
                }
            };
            emit_status(&snapshot);
            Ok(())
        })
    }

    fn prepare(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let root = self.0.clone();
        Box::pin(async move { prepare_in(root, true).await.map_err(platform_error) })
    }

    fn cancel(&self) {
        cancel()
    }

    fn remove(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let root = self.0.clone();
        Box::pin(async move {
            // The transition must finish even if the initiating window closes.
            tokio::spawn(remove_in(root))
                .await
                .map_err(platform_error)?
                .map_err(platform_error)
        })
    }
}

fn verified_bundled(_asset: &Asset) -> bool {
    #[cfg(target_os = "linux")]
    {
        verified_bundled_dir(_asset).is_some()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

fn platform_error(error: impl std::fmt::Display) -> BackendError {
    BackendError::new(BackendErrorCode::Platform, error.to_string())
}

type Completion = Option<Result<(), String>>;
struct Job {
    cancel: watch::Sender<bool>,
    done: watch::Receiver<Completion>,
}
struct State {
    status: Status,
    job: Option<Job>,
}
static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| {
    Mutex::new(State {
        status: Status {
            revision: 0,
            phase: Phase::Idle,
            downloaded_bytes: 0,
            total_bytes: assets::current().map_or(0, |a| a.bytes),
            percent: 0.0,
            repository_url: REPOSITORY,
            error: None,
        },
        job: None,
    })
});
static TRANSITION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static UPDATES: LazyLock<watch::Sender<Status>> =
    LazyLock::new(|| watch::channel(STATE.lock().status.clone()).0);

fn emit_status(status: &Status) {
    UPDATES.send_if_modified(|current| {
        if current.revision >= status.revision {
            return false;
        }
        *current = status.clone();
        true
    });
}

impl State {
    fn update(&mut self, phase: Phase, bytes: u64, error: Option<String>) -> Status {
        let s = &mut self.status;
        s.phase = phase;
        s.downloaded_bytes = bytes;
        s.percent = if s.total_bytes == 0 {
            0.0
        } else {
            bytes as f64 * 100.0 / s.total_bytes as f64
        };
        s.error = error;
        s.revision += 1;
        s.clone()
    }
}

fn update_status(phase: Phase, bytes: u64, error: Option<String>) {
    let snapshot = STATE.lock().update(phase, bytes, error);
    emit_status(&snapshot);
}

pub(crate) fn cancel() {
    let state = STATE.lock();
    // Loading commits verified files and opens the libraries as one non-cancellable step.
    if state.status.phase != Phase::Loading {
        if let Some(job) = &state.job {
            job.cancel.send_replace(true);
        }
    }
}

fn installation_lock(root: &Path) -> Result<fs::File> {
    fs::create_dir_all(root)?;
    ensure!(
        fs::symlink_metadata(root)?.is_dir(),
        "Invalid Sherpa support directory"
    );
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(".install.lock"))?;
    file.lock()?;
    Ok(file)
}

async fn remove_in(data_dir: PathBuf) -> Result<()> {
    let _transition = TRANSITION.lock().await;
    ensure!(
        STATE.lock().job.is_none(),
        "Wait for the engine installation to finish or cancel it first"
    );
    #[cfg(windows)]
    ensure!(
        !native::loaded(),
        "Restart OpenLess before removing the loaded inference libraries"
    );
    let root = data_dir.join("runtimes/sherpa-onnx");
    tokio::task::spawn_blocking(move || -> Result<()> {
        if root.try_exists()? {
            // Keep the lock inode stable for another process, and only remove
            // this version's library and staging files, never model weights.
            let _lock = installation_lock(&root)?;
            for folder in [
                root.join(VERSION),
                root.join(format!(".installing-{VERSION}")),
            ] {
                if folder.try_exists()? {
                    fs::remove_dir_all(&folder)
                        .context("Could not remove the local inference library")?;
                }
            }
        }
        Ok(())
    })
    .await??;
    update_status(Phase::Removed, 0, None);
    Ok(())
}

/// All UI windows and backend model requests await the same job and terminal result.
/// Closing a view does not interrupt another consumer.
#[cfg(not(target_os = "linux"))]
pub(crate) async fn prepare() -> Result<()> {
    prepare_in(crate::persistence::data_dir()?, true).await
}

pub(super) async fn prepare_in(data_dir: PathBuf, allow_download: bool) -> Result<()> {
    let (mut done, initial_status) = {
        let _transition = TRANSITION.lock().await;
        let mut state = STATE.lock();
        if state.status.phase == Phase::Ready && native::loaded() {
            return Ok(());
        }
        if let Some(job) = &state.job {
            (job.done.clone(), None)
        } else {
            let (cancel_tx, cancel_rx) = watch::channel(false);
            let (done_tx, done_rx) = watch::channel(None);
            state.job = Some(Job {
                cancel: cancel_tx,
                done: done_rx.clone(),
            });
            let snapshot = state.update(Phase::Checking, 0, None);
            tokio::spawn(async move {
                let result = tokio::spawn(install(data_dir, allow_download, cancel_rx))
                    .await
                    .context("Sherpa installer stopped")
                    .and_then(|r| r);
                let (snapshot, result) = {
                    let mut state = STATE.lock();
                    let cancelled = state.job.take().is_some_and(|job| *job.cancel.borrow());
                    let result = result.map_err(|e| format!("{e:#}"));
                    let (phase, error) = match &result {
                        Ok(()) => (Phase::Ready, None),
                        Err(_) if cancelled => (Phase::Cancelled, None),
                        Err(e) => (Phase::Error, Some(e.clone())),
                    };
                    let bytes = if phase == Phase::Ready {
                        state.status.total_bytes
                    } else {
                        state.status.downloaded_bytes
                    };
                    let snapshot = state.update(phase, bytes, error);
                    (snapshot, result)
                };
                emit_status(&snapshot);
                done_tx.send_replace(Some(result));
            });
            (done_rx, Some(snapshot))
        }
    };
    if let Some(snapshot) = initial_status {
        emit_status(&snapshot);
    }
    let result = done
        .wait_for(Option::is_some)
        .await
        .context("Sherpa installation interrupted")?
        .clone();
    result.unwrap().map_err(anyhow::Error::msg)
}

fn check_cancel(cancel: &watch::Receiver<bool>) -> Result<()> {
    ensure!(!*cancel.borrow(), "Sherpa installation cancelled");
    Ok(())
}
fn begin_load(cancel: &watch::Receiver<bool>, bytes: u64) -> Result<()> {
    let snapshot = {
        let mut state = STATE.lock();
        check_cancel(cancel)?;
        state.update(Phase::Loading, bytes, None)
    };
    emit_status(&snapshot);
    Ok(())
}

fn digest(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    use io::Read;
    let mut file = fs::File::open(path)?;
    let mut buffer = [0u8; 65536];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}
fn verify_libraries(dir: &Path, asset: &Asset) -> Result<()> {
    verify_libraries_inner(dir, asset, true)
}

/// Bundled (package-shipped) libraries may sit next to extra provider/shared
/// libraries, so only the pinned names+digests are checked there.
#[cfg(target_os = "linux")]
fn verify_libraries_lenient(dir: &Path, asset: &Asset) -> Result<()> {
    verify_libraries_inner(dir, asset, false)
}

fn verify_libraries_inner(dir: &Path, asset: &Asset, exact_contents: bool) -> Result<()> {
    ensure!(
        fs::symlink_metadata(dir)?.is_dir(),
        "Invalid Sherpa installation directory"
    );
    if exact_contents {
        ensure!(
            fs::read_dir(dir)?.count() == asset.libraries.len(),
            "Unexpected Sherpa installation contents"
        );
    }
    for &(name, hash) in asset.libraries {
        let file = dir.join(name);
        // Only packaged libraries may be symlinks. Downloaded installs must
        // contain the pinned regular files themselves on every platform.
        let metadata = if exact_contents {
            fs::symlink_metadata(&file)?
        } else {
            fs::metadata(&file)?
        };
        ensure!(
            metadata.is_file() && digest(&file)? == hash,
            "Sherpa library verification failed for {name}"
        );
    }
    Ok(())
}

/// Directories a packaged Linux build may ship the pinned Sherpa libraries in,
/// in priority order. `OPENLESS_SHERPA_RUNTIME_DIR` wins (explicit override),
/// then locations relative to the executable (`.deb` layout:
/// `/usr/lib/openless/openless` -> `/usr/lib/openless/sherpa-onnx/<ver>/`),
/// then the fixed FHS install path.
#[cfg(target_os = "linux")]
fn bundled_runtime_candidates() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    if let Ok(dir) = std::env::var("OPENLESS_SHERPA_RUNTIME_DIR") {
        let dir = dir.trim();
        if !dir.is_empty() {
            out.push(PathBuf::from(dir));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            out.push(dir.join("sherpa-onnx").join(VERSION));
            out.push(dir.join("sherpa-onnx"));
            out.push(dir.join("lib").join("sherpa-onnx").join(VERSION));
            out.push(dir.join("resources").join("sherpa-onnx").join(VERSION));
            // exe in <prefix>/bin -> <prefix>/lib/openless/sherpa-onnx/<ver>
            if let Some(prefix) = dir.parent() {
                out.push(prefix.join("lib").join("openless").join("sherpa-onnx").join(VERSION));
            }
        }
    }
    out.push(Path::new("/usr/lib/openless/sherpa-onnx").join(VERSION));
    out
}

/// Fold `bin/../lib`-style hops out of a path for display/logging:
/// canonicalize when it exists, else lexical normalization (`.` dropped,
/// `name/..` folded; a `..` at the root of an absolute path is dropped,
/// a leading `..` in a relative path is kept).
#[cfg(target_os = "linux")]
fn normalize_path(path: &Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return canonical;
    }
    use std::path::Component;
    let mut prefix: Option<std::ffi::OsString> = None;
    let mut rooted = false;
    let mut parts: Vec<std::ffi::OsString> = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(p) => prefix = Some(p.as_os_str().to_os_string()),
            Component::RootDir => rooted = true,
            Component::CurDir => {}
            Component::ParentDir => {
                if parts.last().is_some_and(|part| part != "..") {
                    parts.pop();
                } else if !rooted && prefix.is_none() {
                    parts.push(component.as_os_str().to_os_string());
                }
            }
            Component::Normal(part) => parts.push(part.to_os_string()),
        }
    }
    let mut out = PathBuf::new();
    if let Some(prefix) = prefix {
        out.push(prefix);
    }
    if rooted {
        out.push("/");
    }
    for part in parts {
        out.push(part);
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

#[cfg(target_os = "linux")]
fn verified_bundled_dir(asset: &Asset) -> Option<PathBuf> {
    // Dedupe + normalize while keeping priority order: candidates built via
    // `exe.parent()` hops must not surface as `.../bin/../lib/...`, and two
    // spellings of one dir must not be probed/logged twice.
    let mut seen = std::collections::HashSet::new();
    for candidate in bundled_runtime_candidates().iter().map(|p| normalize_path(p)) {
        let candidate = &candidate;
        if !seen.insert(candidate.clone()) {
            continue;
        }
        if verify_libraries_lenient(candidate, asset).is_ok() {
            eprintln!("[sherpa] using bundled runtime at {}", candidate.display());
            return Some(candidate.clone());
        }
    }
    None
}

async fn install(
    data_dir: PathBuf,
    allow_download: bool,
    mut cancel: watch::Receiver<bool>,
) -> Result<()> {
    let asset = assets::current()?;
    let root = data_dir.join("runtimes/sherpa-onnx");
    let dir = root.join(VERSION);
    // Different app instances/architectures can share the same data directory. The OS
    // releases this lock on process exit, so an interrupted installation is recoverable.
    let lock_root = root.clone();
    let acquire = tokio::task::spawn_blocking(move || installation_lock(&lock_root));
    let _lock = tokio::select! {
        biased;
        _ = cancel.wait_for(|c| *c) => anyhow::bail!("Sherpa installation cancelled"),
        result = acquire => result??,
    };
    // Previous processes can leave .part files if the OS kills them mid-download.
    // A private fixed staging directory, protected by the lock, also bounds disk usage.
    let work = root.join(format!(".installing-{VERSION}"));
    if work.try_exists()? {
        fs::remove_dir_all(&work)?;
    }
    let existing = dir.clone();
    if tokio::task::spawn_blocking(move || verify_libraries(&existing, asset).is_ok()).await? {
        begin_load(&cancel, asset.bytes)?;
        return tokio::task::spawn_blocking(move || native::load(&dir)).await?;
    }
    // Packaged Linux builds ship the pinned libraries inside the .deb
    // (e.g. /usr/lib/openless/sherpa-onnx/<ver>/); prefer them over downloading.
    #[cfg(target_os = "linux")]
    if let Some(bundled) = tokio::task::spawn_blocking(move || verified_bundled_dir(asset)).await? {
        begin_load(&cancel, asset.bytes)?;
        return tokio::task::spawn_blocking(move || native::load(&bundled)).await?;
    }
    ensure!(
        allow_download,
        "Verified Sherpa runtime missing at {}",
        dir.display()
    );
    check_cancel(&cancel)?;
    fs::create_dir(&work)?;
    let staging = tempfile::tempdir_in(work)?;
    let part = staging.path().join("runtime.tar.bz2.part");
    let download = async {
        update_status(Phase::Downloading, 0, None);
        let url = asset.url();
        #[cfg(not(target_os = "linux"))]
        let builder = crate::polish::http_client_builder(&url, 300);
        #[cfg(target_os = "linux")]
        let builder = reqwest::Client::builder().timeout(std::time::Duration::from_secs(300));
        let mut response = builder.build()?.get(url).send().await?.error_for_status()?;
        let mut file = tokio::fs::File::create(&part).await?;
        let mut bytes = 0;
        let mut last_event = std::time::Instant::now();
        while let Some(chunk) = response.chunk().await? {
            bytes += chunk.len() as u64;
            ensure!(
                bytes <= asset.bytes,
                "Sherpa archive exceeds its pinned size"
            );
            file.write_all(&chunk).await?;
            if bytes == asset.bytes || last_event.elapsed().as_millis() >= 80 {
                update_status(Phase::Downloading, bytes, None);
                last_event = std::time::Instant::now();
            }
        }
        ensure!(
            bytes == asset.bytes,
            "Incomplete Sherpa archive ({bytes}/{} bytes)",
            asset.bytes
        );
        file.flush().await?;
        Ok::<_, anyhow::Error>(())
    };
    tokio::select! {
        biased;
        _ = cancel.wait_for(|c| *c) => anyhow::bail!("Sherpa installation cancelled"),
        result = download => result?,
    }
    tokio::task::spawn_blocking(move || {
        update_status(Phase::Verifying, asset.bytes, None);
        ensure!(
            digest(&part)? == asset.sha256,
            "Sherpa archive SHA-256 mismatch"
        );
        check_cancel(&cancel)?;
        let archive = staging.path().join("runtime.tar.bz2");
        fs::rename(part, &archive)?;
        update_status(Phase::Extracting, asset.bytes, None);
        let extracted = staging.path().join("libraries");
        fs::create_dir(&extracted)?;
        let prefix = Path::new(asset.stem).join("lib");
        let reader = bzip2::read::BzDecoder::new(fs::File::open(archive)?);
        for entry in tar::Archive::new(reader).entries()? {
            check_cancel(&cancel)?;
            let mut entry = entry?;
            let path = entry.path()?;
            // Write only exact allowlisted regular files. Ignore archive links, directories,
            // import libraries and the unused C++ API. Never unpack an archive-supplied path.
            if let Some(&(name, _)) = asset
                .libraries
                .iter()
                .find(|(name, _)| path.as_ref() == prefix.join(name).as_path())
            {
                ensure!(
                    entry.header().entry_type().is_file(),
                    "Invalid archive member {name}"
                );
                io::copy(&mut entry, &mut fs::File::create_new(extracted.join(name))?)?;
            }
        }
        verify_libraries(&extracted, asset)?;
        begin_load(&cancel, asset.bytes)?;
        let old = staging.path().join("previous");
        let replaced = dir.try_exists()?;
        if replaced {
            fs::rename(&dir, &old)?;
        }
        if let Err(e) = fs::rename(extracted, &dir) {
            if replaced {
                fs::rename(old, &dir)?;
            }
            return Err(e.into());
        }
        native::load(&dir)
    })
    .await?
}
