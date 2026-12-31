use crate::{build_identity, types::UpdateChannel, update_source as source};
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use futures_util::future::BoxFuture;
use minisign_verify::{PublicKey, Signature};
use openless_desktop_host::update_source::artifact_fallback::update_get;
use openless_core::updates::{Finalize, Package, Progress, Release};
use semver::Version;
use std::{
    fs::File,
    io::{Read, Seek},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
#[cfg(target_os = "macos")]
use std::path::PathBuf;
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
    // The first update poll fires seconds after launch, under the
    // single-instance lock: the natural place to sweep staging leftovers
    // from an update whose process died between staging and the atomic swap.
    #[cfg(target_os = "macos")]
    cleanup_stale_update_staging_once();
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

async fn fetch(url: Url, tx: &dyn Progress) -> Result<tempfile::NamedTempFile> {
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
    // Windows names the download `openless-update-*.exe` so ShellExecuteExW
    // starts the installer directly and `cleanup_stale_installers_in` can
    // recognize leftovers of an interrupted install on the next startup.
    #[cfg(windows)]
    let tmp = tempfile::Builder::new()
        .prefix("openless-update-")
        .suffix(".exe")
        .tempfile()?;
    #[cfg(not(windows))]
    let tmp = tempfile::Builder::new()
        .prefix("openless-")
        .suffix(".tar.gz")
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
            tx.report(received, total);
            last = Instant::now();
        }
    }
    ensure!(
        received > 0 && total.is_none_or(|n| n == received),
        "incomplete download"
    );
    file.flush().await?;
    file.sync_all().await?;
    tx.report(received, total);
    Ok(tmp)
}

impl Package for Candidate {
    fn prepare(&self, progress: Box<dyn Progress>) -> BoxFuture<'static, Result<Finalize>> {
        let package = self.clone();
        Box::pin(async move {
            let resolved = source::resolve_artifact_download_url(package.url.as_str()).await;
            let artifact = match fetch(Url::parse(&resolved)?, progress.as_ref()).await {
                Ok(file) => file,
                Err(error) => {
                    let Some(retry) = source::github_fallback_for_cdn_artifact(&resolved) else {
                        return Err(error);
                    };
                    fetch(Url::parse(&retry)?, progress.as_ref()).await?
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
    let parent = installed.parent().context("no parent")?.to_owned();
    // App Translocation runs a quarantined app from a read-only mount, and a
    // non-writable install directory can host neither the staging tree nor the
    // atomic swap: fail before any staging work with actionable guidance.
    ensure!(
        !is_translocated(&installed) && directory_writable(&parent),
        "OpenLess 位于隔离运行位置或目录不可写，请将 OpenLess.app 移到应用程序文件夹后再更新 / \
         OpenLess is running from an isolated location or its directory is not writable; \
         please move OpenLess.app to the Applications folder and try again"
    );
    let previous = installed.metadata()?;
    let staging = tempfile::Builder::new()
        .prefix(".openless-")
        .tempdir_in(&parent)?;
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
    // Bundle metadata is read with NSBundle (objectForInfoDictionaryKey:),
    // replacing the previous `plutil` subprocess.
    for (name, expected) in [
        ("CFBundleIdentifier", build_identity::BUNDLE_ID),
        ("CFBundleExecutable", "openless"),
        ("CFBundleShortVersionString", package.version.as_str()),
    ] {
        ensure!(
            bundle_info_value(&next, name).as_deref() == Some(expected),
            "bundle metadata mismatch"
        );
    }
    ensure!(
        next.join("Contents/MacOS/openless").is_file(),
        "invalid application signature"
    );
    verify_bundle_signature(&next)?;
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
        // The installed app keeps the OS-managed trust and quarantine state.
        // Updating the bundle is never a request to reset a TCC decision.
        // The swapped-in bundle is a new inode and inherits no quarantine
        // xattr, and re-signing an ad-hoc bundle changes its cdhash, so
        // accessibility grants are re-authorized afterwards by the project's
        // existing cdhash cleanup and external guidance flow. The updater
        // never runs permission commands itself.
        std::thread::spawn(move || drop(staging));
        Ok(())
    }))
}

/// Developer ID team identifier for release-signed builds, set by the
/// packaging pipeline via `cargo:rustc-env=OPENLESS_TEAM_ID=...`. Unset for
/// local ad-hoc builds, which have no Apple Developer membership.
#[cfg(target_os = "macos")]
const DEVELOPER_TEAM_ID: Option<&str> = option_env!("OPENLESS_TEAM_ID");

/// The code-signing requirement applied to a freshly staged bundle.
///
/// Developer ID builds pin the identifier, the Apple anchor and the team's
/// organizational unit, so a re-signed impostor cannot pass. Ad-hoc builds
/// (no Apple anchor possible) pin only the identifier, and minisign
/// verification of the downloaded payload in `Candidate::verify` stays the
/// update's cryptographic trust anchor — it is never skipped.
#[cfg(target_os = "macos")]
fn code_requirement_string(bundle_id: &str, team_id: Option<&str>) -> String {
    let mut requirement = format!("identifier \"{bundle_id}\"");
    if let Some(team_id) = team_id {
        requirement.push_str(&format!(
            " and anchor apple generic and certificate leaf[subject.OU] = \"{team_id}\""
        ));
    }
    requirement
}

/// Native replacement for `codesign --verify --strict --deep`: structural
/// signature validation of the staged bundle and its nested code via
/// `SecStaticCodeCheckValidity`, pinned to the requirement from
/// `code_requirement_string`.
#[cfg(target_os = "macos")]
fn verify_bundle_signature(bundle: &Path) -> Result<()> {
    use core_foundation::url::CFURL;
    use security_framework::os::macos::code_signing::{Flags, SecRequirement, SecStaticCode};
    let url = CFURL::from_path(bundle, true).context("staged bundle URL")?;
    let code = SecStaticCode::from_path(&url, Flags::NONE).context("staged bundle code object")?;
    let requirement: SecRequirement = code_requirement_string(
        build_identity::BUNDLE_ID,
        DEVELOPER_TEAM_ID,
    )
    .parse()
    .context("code signing requirement")?;
    code
        .check_validity(Flags::STRICT_VALIDATE | Flags::CHECK_NESTED_CODE, &requirement)
        .context("invalid application signature")
}

/// True when the bundle runs from an App Translocation mount point, where the
/// OS relocated a quarantined app to a read-only volume and in-place updates
/// can never work.
#[cfg(target_os = "macos")]
fn is_translocated(bundle: &Path) -> bool {
    bundle.to_string_lossy().contains("/AppTranslocation/")
}

/// Probes real write access to `dir` by creating and removing a uniquely
/// named temporary directory (create + remove). Permission bits alone would
/// miss ACLs and read-only volumes. The crash-time leftover of this probe is
/// a `.openless-probe-*` directory that startup staging cleanup removes.
#[cfg(target_os = "macos")]
fn directory_writable(dir: &Path) -> bool {
    tempfile::Builder::new()
        .prefix(".openless-probe-")
        .tempdir_in(dir)
        .is_ok()
}

/// Reads one `Info.plist` value from `bundle` with `NSBundle`
/// (`bundleWithPath:` + `objectForInfoDictionaryKey:`), replacing the
/// previous `plutil -extract` subprocess. Both calls return autoreleased
/// objects handled by the pool; nothing is released manually.
#[cfg(target_os = "macos")]
fn bundle_info_value(bundle: &Path, key: &str) -> Option<String> {
    use objc2::{
        msg_send,
        rc::autoreleasepool,
        runtime::{AnyClass, AnyObject},
    };
    use objc2_foundation::NSString;
    autoreleasepool(|_| unsafe {
        let class = AnyClass::get("NSBundle")?;
        let path = NSString::from_str(bundle.to_str()?);
        let bundle: *mut AnyObject = msg_send![class, bundleWithPath: &*path];
        if bundle.is_null() {
            return None;
        }
        let key = NSString::from_str(key);
        let value: *mut NSString = msg_send![bundle, objectForInfoDictionaryKey: &*key];
        if value.is_null() {
            return None;
        }
        let utf8: *const std::os::raw::c_char = msg_send![value, UTF8String];
        if utf8.is_null() {
            return None;
        }
        Some(
            std::ffi::CStr::from_ptr(utf8)
                .to_string_lossy()
                .into_owned(),
        )
    })
}

/// Startup hook: sweeps staging leftovers of interrupted updates once per
/// process. Runs from `check` (the first poll fires seconds after launch,
/// under the single-instance lock).
#[cfg(target_os = "macos")]
pub(crate) fn cleanup_stale_update_staging_once() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let Some(parent) = staging_parent() else {
            return;
        };
        let removed = cleanup_stale_update_staging_in(&parent);
        if removed > 0 {
            log::info!(
                "removed {removed} leftover update staging directories in {}",
                parent.display()
            );
        }
    })
}

/// The parent directory of the installed bundle (e.g. `/Applications`), only
/// when the executable really lives in an `.app` bundle like packaged builds
/// do (dev builds return `None` and skip the sweep).
#[cfg(target_os = "macos")]
fn staging_parent() -> Option<PathBuf> {
    let binary = std::env::current_exe().ok()?.canonicalize().ok()?;
    let bundle = binary.ancestors().nth(2)?;
    if bundle.extension().is_some_and(|ext| ext == "app") {
        binary.ancestors().nth(3).map(Path::to_path_buf)
    } else {
        None
    }
}

/// Removes `.openless-*` staging directories left in `dir` by an update whose
/// process died between staging and the atomic swap. Only entries whose name
/// starts exactly with `.openless-` and that are real directories (never
/// symlinks) are removed; inside them, symlinks are unlinked without being
/// followed, so the traversal can never reach data outside the staging tree.
/// Returns the number of staging directories successfully removed.
#[cfg(target_os = "macos")]
fn cleanup_stale_update_staging_in(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(".openless-"))
        })
        .filter(|entry| {
            std::fs::symlink_metadata(entry.path())
                .map(|meta| meta.is_dir())
                .unwrap_or(false)
        })
        .filter(|entry| remove_tree_without_symlink_follow(&entry.path(), 0).is_ok())
        .count()
}

/// Recursively removes a verified real directory, never following symlinks:
/// real subdirectories are recursed into, everything else (files and any kind
/// of symlink) is unlinked itself. Depth-capped so a hostile leftover cannot
/// exhaust the stack.
#[cfg(target_os = "macos")]
fn remove_tree_without_symlink_follow(root: &Path, depth: usize) -> std::io::Result<()> {
    const DEPTH_LIMIT: usize = 32;
    if depth > DEPTH_LIMIT {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "staging tree too deeply nested",
        ));
    }
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        let child = entry.path();
        if std::fs::symlink_metadata(&child)?.is_dir() {
            remove_tree_without_symlink_follow(&child, depth + 1)?;
        } else {
            std::fs::remove_file(&child)?;
        }
    }
    std::fs::remove_dir(root)
}

#[cfg(windows)]
fn stage(package: &Candidate, archive: tempfile::NamedTempFile) -> Result<Finalize> {
    use std::{
        fs::OpenOptions,
        os::windows::fs::OpenOptionsExt,
    };
    let path = archive.into_temp_path();
    let mut locked = OpenOptions::new().read(true).share_mode(1).open(&path)?;
    package
        .verify(&mut locked)
        .context("invalid installer signature")?;
    Ok(Box::new(move || {
        // Authenticode verification runs after the minisign payload check
        // and before the installer is started.
        verify_authenticode(&path)?;
        // The read handle shares only FILE_SHARE_READ: close it now so the
        // TempPath drop at the end of this closure can actually delete the
        // installer file (or leave it delete-pending while the installer
        // still holds it).
        drop(locked);
        launch_installer(&path)
    }))
}

/// Explicit build-time opt-out for ad-hoc Windows test builds whose
/// installer carries no Authenticode signature. Never set by default: a
/// failed `WinVerifyTrust` status fails the update loudly unless this exact
/// variable is defined at compile time.
#[cfg(windows)]
const ALLOW_UNSIGNED_WINDOWS_INSTALLER: bool =
    option_env!("OPENLESS_ALLOW_UNSIGNED_WINDOWS_INSTALLER").is_some();

/// Pure verdict rule for the `WinVerifyTrust` status: only `0` is success
/// (the return value is a `LONG`, not a HRESULT that `SUCCEEDED` would
/// accept). A non-zero status fails loudly unless the ad-hoc build opted out
/// via `OPENLESS_ALLOW_UNSIGNED_WINDOWS_INSTALLER`; the opt-out is logged and
/// minisign stays the only trust anchor in that case.
#[cfg(any(windows, test))]
fn authenticode_outcome(status: i32, allow_unsigned: bool) -> Result<()> {
    if status == 0 {
        return Ok(());
    }
    ensure!(
        allow_unsigned,
        "安装包未通过 Windows Authenticode 校验，已拒绝启动安装器（WinVerifyTrust 状态码 0x{:08X}）",
        status as u32
    );
    log::warn!(
        "Authenticode 校验按显式配置跳过（WinVerifyTrust 状态码 0x{:08X}），以 minisign 为唯一信任锚 / \
         Authenticode skipped per explicit build-time opt-out; minisign remains the only trust anchor",
        status as u32
    );
    Ok(())
}

/// Authenticode verification of the downloaded installer via `WinVerifyTrust`
/// (`WINTRUST_ACTION_GENERIC_VERIFY_V2`), running after the minisign payload
/// check and before the installer is started. The state data returned by
/// `WTD_STATEACTION_VERIFY` is always released with a paired
/// `WTD_STATEACTION_CLOSE` call on the same structure, pass or fail.
#[cfg(windows)]
fn verify_authenticode(path: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::HWND,
            Security::WinTrust::{
                WinVerifyTrust, WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA,
                WINTRUST_FILE_INFO, WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE,
                WTD_STATEACTION_VERIFY, WTD_UI_NONE,
            },
        },
    };
    let file: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(file.as_ptr()),
        ..Default::default()
    };
    let mut action_guid = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let mut trust = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        dwStateAction: WTD_STATEACTION_VERIFY,
        ..Default::default()
    };
    trust.Anonymous.pFile = &mut file_info;
    // SAFETY: `file` is NUL-terminated and stays live across both calls, the
    // action GUID is a valid local, and `trust` is fully initialized with
    // `pFile` pointing at `file_info`.
    let status = unsafe {
        WinVerifyTrust(
            HWND::default(),
            &mut action_guid,
            &mut trust as *mut WINTRUST_DATA as *mut core::ffi::c_void,
        )
    };
    // Always release the state data of the VERIFY call, whatever the verdict;
    // the CLOSE return value is ignored.
    trust.dwStateAction = WTD_STATEACTION_CLOSE;
    let _ = unsafe {
        WinVerifyTrust(
            HWND::default(),
            &mut action_guid,
            &mut trust as *mut WINTRUST_DATA as *mut core::ffi::c_void,
        )
    };
    authenticode_outcome(status, ALLOW_UNSIGNED_WINDOWS_INSTALLER)
}

/// Launches the verified NSIS installer via `ShellExecuteExW` with the
/// "open" verb and the installer's own `/P /UPDATE /R` contract, replacing
/// the previous `ShellExecuteW` call. The verification read handle is closed
/// by the caller first, so the drop of the `TempPath` at the end of the
/// finalize closure deletes the installer immediately, or leaves it
/// delete-pending while the running installer holds it; whatever the
/// installer keeps alive until exit is swept by the next startup's
/// `cleanup_stale_installers_once` (the old `path.keep()` leaked the file
/// forever).
#[cfg(windows)]
fn launch_installer(path: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::{w, PCWSTR},
        Win32::{
            Foundation::CloseHandle,
            UI::{
                Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
                WindowsAndMessaging::SW_SHOWNORMAL,
            },
        },
    };
    let exe: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("open"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: w!("/P /UPDATE /R"),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: `sei` is fully initialized above and `exe` stays live for the
    // duration of the call.
    unsafe { ShellExecuteExW(&mut sei) }
        .map_err(|error| anyhow::anyhow!("The installer was not started: {error}"))?;
    if !sei.hProcess.is_invalid() {
        // SAFETY: the handle was produced by the successful call above with
        // SEE_MASK_NOCLOSEPROCESS, and is only valid until closed here.
        let _ = unsafe { CloseHandle(sei.hProcess) };
    }
    // Legacy compat check: ShellExecuteExW reports SE_ERR_* (< 32) here even
    // when the BOOL-level failure is not surfaced as a windows-core error.
    // Kept after the handle close so an error return cannot leak hProcess.
    ensure!(sei.hInstApp.0 as isize > 32, "The installer was not started");
    Ok(())
}

/// Called once at Windows startup (from `main.rs`, `#[cfg(windows)]`) to
/// sweep the system temp directory for installers left behind by an
/// interrupted or restarted update.
#[cfg(windows)]
pub(crate) fn cleanup_stale_installers_once() {
    let removed = cleanup_stale_installers_in(&std::env::temp_dir());
    if removed > 0 {
        log::info!("removed {removed} leftover update installers from the temp directory");
    }
}

/// Removes leftover downloaded installers matching the exact prefix and
/// suffix that `fetch` creates on Windows (`openless-update-*.exe`) from
/// `dir`. Only regular files are removed: symlinks and every other entry are
/// skipped and never followed (`symlink_metadata` does not resolve links).
/// Files still held by a running installer fail to delete and are simply
/// skipped, left for the next startup. Returns the number of files removed.
#[cfg(any(windows, test))]
pub(crate) fn cleanup_stale_installers_in(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with("openless-update-") && name.ends_with(".exe"))
        })
        .filter(|entry| {
            std::fs::symlink_metadata(entry.path())
                .map(|meta| meta.is_file())
                .unwrap_or(false)
        })
        .filter(|entry| std::fs::remove_file(entry.path()).is_ok())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    // -- App Translocation detection --------------------------------------

    #[cfg(target_os = "macos")]
    #[test]
    fn translocated_bundle_paths_are_detected() {
        assert!(is_translocated(Path::new(
            "/Volumes/AppTranslocation/ABCDEF1234/d/OpenLess.app"
        )));
        assert!(is_translocated(Path::new(
            "/private/var/folders/AppTranslocation/deadbeef/d/OpenLess.app/Contents/MacOS/openless"
        )));
        assert!(!is_translocated(Path::new("/Applications/OpenLess.app")));
        assert!(!is_translocated(Path::new(
            "/Applications/OpenLess.app/Contents/MacOS/openless"
        )));
        assert!(!is_translocated(Path::new("/Volumes/OpenLess.app")));
    }

    // -- Code signing requirement -----------------------------------------

    #[cfg(target_os = "macos")]
    #[test]
    fn developer_id_requirement_pins_identifier_anchor_and_team() {
        assert_eq!(
            code_requirement_string("com.openless.app", Some("TEAM1234ABCD")),
            "identifier \"com.openless.app\" and anchor apple generic and \
             certificate leaf[subject.OU] = \"TEAM1234ABCD\""
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn ad_hoc_requirement_only_pins_the_identifier() {
        // Ad-hoc builds cannot require an Apple anchor; minisign stays the
        // cryptographic trust anchor.
        assert_eq!(
            code_requirement_string("com.openless.app", None),
            "identifier \"com.openless.app\""
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn production_requirement_pins_this_builds_bundle_id() {
        let requirement =
            code_requirement_string(build_identity::BUNDLE_ID, DEVELOPER_TEAM_ID);
        assert!(requirement.starts_with(&format!(
            "identifier \"{}\"",
            build_identity::BUNDLE_ID
        )));
    }

    // -- macOS staging cleanup ---------------------------------------------

    #[cfg(target_os = "macos")]
    #[test]
    fn stale_staging_directories_are_removed_without_following_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        // A stale real staging directory with bundle contents is removed.
        let stale = dir.path().join(".openless-stale1");
        std::fs::create_dir_all(stale.join("OpenLess.app/Contents/MacOS")).unwrap();
        std::fs::write(stale.join("OpenLess.app/Contents/MacOS/openless"), b"old").unwrap();
        // A symlink inside it is unlinked itself; its external target is
        // never followed.
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("precious"), b"keep").unwrap();
        std::os::unix::fs::symlink(outside.path(), stale.join("OpenLess.app/link")).unwrap();
        // A symlink named like a staging directory is skipped: the linked
        // target's content must survive untouched.
        let target = tempfile::tempdir().unwrap();
        std::fs::write(target.path().join("precious"), b"keep").unwrap();
        std::os::unix::fs::symlink(target.path(), dir.path().join(".openless-evil")).unwrap();
        // Unrelated entries are never touched.
        std::fs::create_dir(dir.path().join("OpenLess.app")).unwrap();
        std::fs::create_dir(dir.path().join("other-dir")).unwrap();
        std::fs::write(dir.path().join(".openless-not-a-dir"), b"file").unwrap();

        let removed = cleanup_stale_update_staging_in(dir.path());

        assert_eq!(removed, 1);
        assert!(!stale.exists());
        assert!(dir.path().join("OpenLess.app").is_dir());
        assert!(dir.path().join("other-dir").is_dir());
        assert!(dir.path().join(".openless-not-a-dir").is_file());
        assert!(outside.path().join("precious").is_file());
        assert!(
            dir.path()
                .join(".openless-evil")
                .symlink_metadata()
                .is_ok(),
            "the skipped symlink itself stays"
        );
        assert!(target.path().join("precious").is_file());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn staging_cleanup_ignores_missing_directories() {
        assert_eq!(
            cleanup_stale_update_staging_in(Path::new(
                "/nonexistent/openless-staging-sweep-probe"
            )),
            0
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn writable_probe_reflects_directory_permissions() {
        // Root ignores file permissions, so the negative case is only
        // meaningful for a regular user.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        assert!(directory_writable(dir.path()));
        let readonly = tempfile::tempdir().unwrap();
        let mut permissions = readonly.path().metadata().unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(readonly.path(), permissions).unwrap();
        let result = directory_writable(readonly.path());
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = readonly.path().metadata().unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(readonly.path(), permissions).unwrap();
        assert!(!result);
    }

    // -- Authenticode verdict rule ------------------------------------------

    #[test]
    fn authenticode_zero_status_always_passes() {
        assert!(authenticode_outcome(0, false).is_ok());
        assert!(authenticode_outcome(0, true).is_ok());
    }

    #[test]
    fn authenticode_failure_requires_the_explicit_unsigned_opt_out() {
        let no_signature = 0x800B0100_u32 as i32; // TRUST_E_NOSIGNATURE
        let untrusted_root = 0x800B0109_u32 as i32; // CERT_E_UNTRUSTEDROOT
        let error = authenticode_outcome(no_signature, false).unwrap_err();
        assert!(
            error.to_string().contains("0x800B0100"),
            "error must contain the hex status code: {error}"
        );
        assert!(authenticode_outcome(untrusted_root, false).is_err());
        assert!(authenticode_outcome(no_signature, true).is_ok());
        assert!(authenticode_outcome(untrusted_root, true).is_ok());
    }

    // -- Windows installer leftovers ----------------------------------------

    #[test]
    fn stale_installers_are_swept_by_exact_prefix_and_suffix() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "openless-update-abc.exe",
            "openless-update-def.exe",
            "openless-update-.exe",
        ] {
            std::fs::write(dir.path().join(name), b"installer").unwrap();
        }
        for name in [
            "openless-update-abc.txt",
            "other.exe",
            "not-openless-update-x.exe",
            "openless-update-abc.exe.bak",
        ] {
            std::fs::write(dir.path().join(name), b"keep").unwrap();
        }

        let removed = cleanup_stale_installers_in(dir.path());

        assert_eq!(removed, 3);
        assert!(!dir.path().join("openless-update-abc.exe").exists());
        assert!(!dir.path().join("openless-update-def.exe").exists());
        assert!(!dir.path().join("openless-update-.exe").exists());
        assert!(dir.path().join("openless-update-abc.txt").is_file());
        assert!(dir.path().join("other.exe").is_file());
        assert!(dir.path().join("not-openless-update-x.exe").is_file());
        assert!(dir.path().join("openless-update-abc.exe.bak").is_file());
    }

    #[test]
    fn installer_sweep_ignores_missing_directories() {
        assert_eq!(
            cleanup_stale_installers_in(Path::new(
                "/nonexistent/openless-installer-sweep-probe"
            )),
            0
        );
    }

    #[cfg(unix)]
    #[test]
    fn installer_sweep_never_follows_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        std::fs::write(target.path().join("real-installer.exe"), b"real").unwrap();
        std::os::unix::fs::symlink(
            target.path().join("real-installer.exe"),
            dir.path().join("openless-update-link.exe"),
        )
        .unwrap();

        let removed = cleanup_stale_installers_in(dir.path());

        assert_eq!(removed, 0);
        assert!(
            dir.path()
                .join("openless-update-link.exe")
                .symlink_metadata()
                .is_ok(),
            "the symlink itself is left alone"
        );
        assert!(target.path().join("real-installer.exe").is_file());
    }
}
