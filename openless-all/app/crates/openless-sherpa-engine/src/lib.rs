mod assets;
pub mod backend;
pub mod native;

use anyhow::{ensure, Context, Result};
use assets::{Asset, REPOSITORY, VERSION};
use parking_lot::Mutex;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{LazyLock, OnceLock},
};
use tokio::{io::AsyncWriteExt, sync::watch};

pub type HttpClientBuilderFn = fn(&str, u64) -> reqwest::ClientBuilder;

fn default_http_client_builder(_url: &str, timeout_secs: u64) -> reqwest::ClientBuilder {
    reqwest::Client::builder().timeout(std::time::Duration::from_secs(timeout_secs))
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Idle,
    Checking,
    Downloading,
    Verifying,
    Extracting,
    Loading,
    Ready,
    Removed,
    Cancelled,
    Error,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    revision: u64,
    phase: Phase,
    downloaded_bytes: u64,
    total_bytes: u64,
    percent: f64,
    repository_url: &'static str,
    error: Option<String>,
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
type Listener = Box<dyn Fn(&Status) + Send + Sync>;
static LISTENER: OnceLock<Listener> = OnceLock::new();

pub fn listen(listener: impl Fn(&Status) + Send + Sync + 'static) {
    let _ = LISTENER.set(Box::new(listener));
}

pub fn status() -> Status {
    STATE.lock().status.clone()
}

fn emit_status(status: &Status) {
    if let Some(emit) = LISTENER.get() {
        emit(status);
    }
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

pub fn cancel() {
    let state = STATE.lock();
    // Loading commits verified files and opens the libraries as one non-cancellable step.
    if state.status.phase != Phase::Loading {
        if let Some(job) = &state.job {
            job.cancel.send_replace(true);
        }
    }
}

pub async fn remove_in(data_dir: PathBuf) -> Result<()> {
    cancel();
    let active_done = STATE.lock().job.as_ref().map(|job| job.done.clone());
    if let Some(mut done) = active_done {
        let _ = done.wait_for(Option::is_some).await;
    }
    let root = data_dir.join("runtimes/sherpa-onnx");
    tokio::task::spawn_blocking(move || -> Result<()> {
        if root.try_exists()? {
            fs::remove_dir_all(&root).with_context(|| {
                format!(
                    "Failed to delete Sherpa support library at {}",
                    root.display()
                )
            })?;
        }
        Ok(())
    })
    .await??;
    update_status(Phase::Removed, 0, None);
    Ok(())
}

/// All UI windows and backend model requests await the same job and terminal result.
/// Dropping an IPC future does not cancel the installation for another consumer.
pub async fn prepare_in(data_dir: PathBuf, allow_download: bool) -> Result<()> {
    prepare_in_with_client(data_dir, allow_download, default_http_client_builder).await
}

pub async fn prepare_in_with_client(
    data_dir: PathBuf,
    allow_download: bool,
    build_client: HttpClientBuilderFn,
) -> Result<()> {
    let (mut done, initial_status) = {
        let mut state = STATE.lock();
        if state.status.phase == Phase::Ready {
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
                let result = tokio::spawn(install(data_dir, allow_download, build_client, cancel_rx))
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
    ensure!(
        fs::symlink_metadata(dir)?.is_dir(),
        "Invalid Sherpa installation directory"
    );
    ensure!(
        fs::read_dir(dir)?.count() == asset.libraries.len(),
        "Unexpected Sherpa installation contents"
    );
    for &(name, hash) in asset.libraries {
        let file = dir.join(name);
        ensure!(
            fs::symlink_metadata(&file)?.is_file() && digest(&file)? == hash,
            "Sherpa library verification failed for {name}"
        );
    }
    Ok(())
}

async fn install(
    data_dir: PathBuf,
    allow_download: bool,
    build_client: HttpClientBuilderFn,
    mut cancel: watch::Receiver<bool>,
) -> Result<()> {
    let asset = assets::current()?;
    let root = data_dir.join("runtimes/sherpa-onnx");
    let dir = root.join(VERSION);
    // Different app instances/architectures can share the same data directory. The OS
    // releases this lock on process exit, so an interrupted installation is recoverable.
    let lock_root = root.clone();
    let acquire = tokio::task::spawn_blocking(move || -> Result<fs::File> {
        fs::create_dir_all(&lock_root)?;
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_root.join(".install.lock"))?;
        file.lock()?;
        Ok(file)
    });
    let _lock = tokio::select! {
        biased;
        _ = cancel.wait_for(|c| *c) => anyhow::bail!("Sherpa installation cancelled"),
        result = acquire => result??,
    };
    // Previous processes can leave .part files if the OS kills them mid-download.
    // A private fixed staging directory, protected by the lock, also bounds disk usage.
    let work = root.join(".installing-v1.13.8");
    if work.try_exists()? {
        fs::remove_dir_all(&work)?;
    }
    let existing = dir.clone();
    if tokio::task::spawn_blocking(move || verify_libraries(&existing, asset).is_ok()).await? {
        begin_load(&cancel, asset.bytes)?;
        return tokio::task::spawn_blocking(move || native::load(&dir)).await?;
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
        let builder = build_client(&url, 300);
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
