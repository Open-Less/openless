use crate::{build_identity, types::UpdateChannel, update_source as source};
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use futures_util::future::BoxFuture;
use minisign_verify::{PublicKey, Signature};
use openless_desktop_host::update_source::artifact_fallback::update_get;
use openless_ui::updates::{Finalize, Package, Progress, Release};
use semver::Version;
use std::{
    fs::File,
    io::{Read, Seek},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::io::AsyncWriteExt;
use url::Url;

#[cfg(target_os = "macos")]
const TARGET: &str = "darwin";
#[cfg(windows)]
const TARGET: &str = "windows";
const ARCH: &str = std::env::consts::ARCH;
const LIMIT: u64 = 768 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Clone, serde::Deserialize)]
struct Candidate {
    version: String,
    url: Url,
    signature: String,
    notes: Option<String>,
}

fn decode(text: &str) -> Result<String> {
    Ok(String::from_utf8(STANDARD.decode(text.trim())?)?)
}

impl Candidate {
    fn matches_build(&self, signature: &Signature) -> bool {
        let suffix = if cfg!(windows) { ".exe" } else { ".app.tar.gz" };
        let file = format!("OpenLess-gpui-{TARGET}-{ARCH}{suffix}");
        let comment = signature.trusted_comment();
        let field = |key: &str| comment.split('\t').find_map(|item| item.strip_prefix(key));
        field("version:") == Some(self.version.as_str()) && field("file:") == Some(file.as_str())
    }
    fn parse(json: serde_json::Value, channel: UpdateChannel) -> Result<Option<Self>> {
        let item: Self = serde_json::from_value(json)?;
        let version = Version::parse(&item.version)?;
        let stable = matches!(channel, UpdateChannel::Stable);
        ensure!(version.pre.is_empty() == stable, "wrong release channel");
        if !stable {
            ensure!(
                version
                    .pre
                    .as_str()
                    .to_ascii_lowercase()
                    .starts_with("beta."),
                "wrong prerelease"
            )
        }
        if !version
            .cmp_precedence(&Version::parse(env!("CARGO_PKG_VERSION"))?)
            .is_gt()
        {
            return Ok(None);
        }
        ensure!(item.signature.len() <= 8192, "invalid signature length");
        Signature::decode(&decode(&item.signature)?)?;
        let url = &item.url;
        ensure!(
            url.scheme() == "https"
                && url.username().is_empty()
                && url.password().is_none()
                && url.port().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
                && match url.host_str() {
                    Some("github.com") => url
                        .path()
                        .starts_with("/Open-Less/openless/releases/download/"),
                    Some("dl.aeoform.com") =>
                        source::github_fallback_for_cdn_artifact(url.as_str()).is_some(),
                    _ => false,
                },
            "unexpected update source"
        );
        Ok(Some(item))
    }
    fn release(self) -> Result<Release> {
        let signature = Signature::decode(&decode(&self.signature)?)?;
        let native =
            build_identity::BUNDLE_ID == "com.openless.app" && self.matches_build(&signature);
        Ok(Release {
            version: self.version.clone(),
            notes: self
                .notes
                .as_deref()
                .unwrap_or("")
                .chars()
                .take(3200)
                .collect(),
            package: if native { Some(Arc::new(self)) } else { None },
        })
    }
    fn verify(&self, file: &mut File) -> Result<()> {
        let key = PublicKey::decode(&decode(env!("OPENLESS_UPDATER_PUBKEY"))?)?;
        let signature = Signature::decode(&decode(&self.signature)?)?;
        let mut verifier = key.verify_stream(&signature)?;
        let mut buf = vec![0u8; 128 * 1024];
        loop {
            let len = file.read(&mut buf)?;
            if len == 0 {
                break;
            }
            verifier.update(&buf[..len])
        }
        verifier.finalize()?;
        ensure!(
            self.matches_build(&signature),
            "signed build does not match"
        );
        file.rewind()?;
        Ok(())
    }
}

async fn mirror(channel: UpdateChannel) -> Result<Option<Candidate>> {
    let url = Url::parse(&source::manifest_url(channel, TARGET, ARCH))?;
    let mut response = update_get(url, TIMEOUT, false)
        .await
        .map_err(anyhow::Error::msg)?;
    if response.status().as_u16() == 204 {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= 1024 * 1024,
            "oversized manifest"
        );
        bytes.extend_from_slice(&chunk)
    }
    Candidate::parse(serde_json::from_slice(&bytes)?, channel)
}

pub(super) async fn check(channel: UpdateChannel) -> Result<Option<Release>> {
    let (mirror, github) = tokio::join!(mirror(channel), async {
        let json = tokio::time::timeout(TIMEOUT, source::github_manifest(channel))
            .await?
            .map_err(anyhow::Error::msg)?;
        Candidate::parse(json, channel)
    });
    let chosen = match (mirror, github) {
        (Ok(Some(left)), Ok(Some(right))) => {
            let samples = if Version::parse(&left.version)?
                .cmp_precedence(&Version::parse(&right.version)?)
                .is_eq()
            {
                tokio::join!(
                    source::probe_download(&left.url),
                    source::probe_download(&right.url)
                )
            } else {
                (None, None)
            };
            match source::choose_release(&left.version, &right.version, samples.0, samples.1)
                .map_err(anyhow::Error::msg)?
            {
                source::ReleaseSource::Mirror => left,
                source::ReleaseSource::Github => right,
            }
        }
        (Ok(Some(v)), _) | (_, Ok(Some(v))) => v,
        (Ok(None), _) | (_, Ok(None)) => return Ok(None),
        (Err(_), Err(_)) => anyhow::bail!("release sources unavailable"),
    };
    Ok(Some(chosen.release()?))
}

async fn fetch(url: Url, tx: &Progress) -> Result<tempfile::NamedTempFile> {
    let timeout = if url.host_str() == Some("dl.aeoform.com") {
        120
    } else {
        600
    };
    let mut response = update_get(url, Duration::from_secs(timeout), false)
        .await
        .map_err(anyhow::Error::msg)?;
    ensure!(response.status().as_u16() == 200, "unexpected HTTP status");
    let total = response.content_length();
    ensure!(
        total.is_none_or(|n| n > 0 && n <= LIMIT),
        "invalid update size"
    );
    let tmp = tempfile::Builder::new()
        .prefix("openless-")
        .suffix(if cfg!(windows) { ".exe" } else { ".tar.gz" })
        .tempfile()?;
    let mut file = tokio::fs::File::from_std(tmp.reopen()?);
    let mut received = 0;
    let mut last = Instant::now();
    while let Some(chunk) = response.chunk().await? {
        received += chunk.len() as u64;
        ensure!(
            received <= LIMIT && !tx.is_closed(),
            "download no longer valid"
        );
        file.write_all(&chunk).await?;
        if last.elapsed() >= Duration::from_millis(100) {
            tx.send_replace((received, total));
            last = Instant::now();
        }
    }
    ensure!(
        received > 0 && total.is_none_or(|n| n == received),
        "incomplete download"
    );
    file.flush().await?;
    file.sync_all().await?;
    tx.send_replace((received, total));
    Ok(tmp)
}

impl Package for Candidate {
    fn prepare(&self, progress: Progress) -> BoxFuture<'static, Result<Finalize>> {
        let package = self.clone();
        Box::pin(async move {
            let resolved = source::resolve_artifact_download_url(package.url.as_str()).await;
            let artifact = match fetch(Url::parse(&resolved)?, &progress).await {
                Ok(file) => file,
                Err(error) => {
                    let Some(retry) = source::github_fallback_for_cdn_artifact(&resolved) else {
                        return Err(error);
                    };
                    fetch(Url::parse(&retry)?, &progress).await?
                }
            };
            tokio::task::spawn_blocking(move || stage(&package, artifact)).await?
        })
    }
}

#[cfg(target_os = "macos")]
fn stage(package: &Candidate, mut archive: tempfile::NamedTempFile) -> Result<Finalize> {
    use std::{
        ffi::CString,
        os::unix::{ffi::OsStrExt, fs::MetadataExt},
        path::Path,
        process::Command,
    };
    package.verify(archive.as_file_mut())?;
    let binary = std::env::current_exe()?.canonicalize()?;
    let installed = binary
        .ancestors()
        .nth(3)
        .context("not a bundle")?
        .to_owned();
    ensure!(
        installed.extension().is_some_and(|ext| ext == "app")
            && binary == installed.join("Contents/MacOS/openless"),
        "unexpected installation layout"
    );
    let previous = installed.metadata()?;
    let staging = tempfile::Builder::new()
        .prefix(".openless-")
        .tempdir_in(installed.parent().context("no parent")?)?;
    std::fs::set_permissions(
        staging.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )?;
    let next = staging.path().join("OpenLess.app");
    let gzip = flate2::read::GzDecoder::new(archive.as_file_mut());
    let mut tar = tar::Archive::new(gzip);
    let mut size = 0u64;
    for item in tar.entries()? {
        let mut entry = item?;
        let kind = entry.header().entry_type();
        ensure!(kind.is_file() || kind.is_dir(), "unsupported bundle entry");
        ensure!(
            entry.path()?.starts_with(Path::new("OpenLess.app")),
            "invalid bundle root"
        );
        size = size
            .checked_add(entry.size())
            .context("bundle size overflow")?;
        ensure!(
            size <= 2 * 1024 * 1024 * 1024 && entry.unpack_in(staging.path())?,
            "invalid bundle"
        );
    }
    let plist = next.join("Contents/Info.plist");
    for (name, expected) in [
        ("CFBundleIdentifier", build_identity::BUNDLE_ID),
        ("CFBundleExecutable", "openless"),
        ("CFBundleShortVersionString", package.version.as_str()),
    ] {
        let result = Command::new("/usr/bin/plutil")
            .args(["-extract", name, "raw", "-o", "-"])
            .arg(&plist)
            .output()?;
        ensure!(
            result.status.success() && std::str::from_utf8(&result.stdout)?.trim() == expected,
            "bundle metadata mismatch"
        );
    }
    ensure!(
        next.join("Contents/MacOS/openless").is_file()
            && Command::new("/usr/bin/codesign")
                .args(["--verify", "--strict", "--deep"])
                .arg(&next)
                .status()?
                .success(),
        "invalid application signature"
    );
    Ok(Box::new(move || {
        let current = installed.metadata()?;
        ensure!(
            previous.dev() == current.dev() && previous.ino() == current.ino(),
            "another update already completed"
        );
        let from = CString::new(next.as_os_str().as_bytes())?;
        let to = CString::new(installed.as_os_str().as_bytes())?;
        // SAFETY: both paths are NUL-terminated and remain live during rename.
        if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let _ = Command::new("/usr/bin/xattr")
            .arg("-cr")
            .arg(&installed)
            .status();
        if env!("CARGO_PKG_VERSION").contains('-') {
            crate::reset_tcc_service("Accessibility", "beta ad-hoc identity refresh");
            if crate::permissions::check_microphone() != openless_core::PermissionState::Granted {
                crate::reset_tcc_service("Microphone", "beta ad-hoc identity refresh");
            }
        }
        std::thread::spawn(move || drop(staging));
        Ok(())
    }))
}

#[cfg(windows)]
fn stage(package: &Candidate, archive: tempfile::NamedTempFile) -> Result<Finalize> {
    use std::{
        fs::OpenOptions,
        os::windows::{ffi::OsStrExt, fs::OpenOptionsExt},
    };
    let path = archive.into_temp_path();
    let mut locked = OpenOptions::new().read(true).share_mode(1).open(&path)?;
    package
        .verify(&mut locked)
        .context("invalid installer signature")?;
    Ok(Box::new(move || {
        let _lock = locked;
        use windows::{
            core::{w, PCWSTR},
            Win32::{
                Foundation::HWND,
                UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOW},
            },
        };
        let exe: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let result = unsafe {
            ShellExecuteW(
                HWND::default(),
                w!("open"),
                PCWSTR(exe.as_ptr()),
                w!("/P /UPDATE /R"),
                PCWSTR::null(),
                SW_SHOW,
            )
        };
        ensure!(result.0 as isize > 32, "The installer was not started");
        let _ = path.keep();
        Ok(())
    }))
}
