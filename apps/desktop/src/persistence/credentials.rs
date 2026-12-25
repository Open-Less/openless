use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use futures_util::future::BoxFuture;
use parking_lot::Mutex;
use zeroize::Zeroizing;

mod accounts;
mod schema;
mod storage;
mod sync;
mod worker;

#[cfg(target_os = "macos")]
#[path = "../../../../platforms/macos/host/src/persistence/credentials/macos_vault.rs"]
mod macos_vault;

#[cfg(target_os = "macos")]
#[path = "../../../../platforms/macos/host/src/persistence/credentials/macos_keychain.rs"]
mod macos_keychain;

#[cfg(test)]
mod tests;

use openless_core::ChannelKind;
pub(crate) use schema::CredentialConfigurationSnapshot;
pub use schema::{CredentialAccount, CredentialsSnapshot};
pub(crate) use storage::{redacted_vault_error_message, VaultCommitFailure};

use accounts::{
    active_llm_extra_headers_json, active_llm_temperature_string, active_omni_extra_headers_json,
    active_omni_temperature_string, apply_credential_metadata, channel_has_secrets,
    configuration_snapshot_from_root, credential_metadata, llm_context_window,
    llm_extra_headers_json, llm_temperature_string, lookup_account, lookup_account_for,
    lookup_cloud_sync_custom_token, lookup_marketplace_github_token, lookup_omni_account,
    omni_extra_headers_json, omni_realtime_options_json, omni_temperature_string,
    parse_extra_headers_json, parse_llm_temperature, parse_omni_extra_headers_for_provider,
    parse_omni_realtime_options, resolved_active_asr_provider,
    set_llm_context_window_for_provider_in_root, set_llm_extra_headers_for_provider_in_root,
    set_llm_temperature_for_provider_in_root, set_omni_realtime_options_in_root, write_account,
    write_cloud_sync_custom_token, write_marketplace_github_token, write_omni_account,
};
use schema::{clean_credentials, legacy_vault_has_credentials, migrate_channels, CredsRoot};
#[cfg(target_os = "macos")]
use storage::{decode_single_credentials, KEYRING_SINGLE_CREDENTIALS_ACCOUNT, MACOS_LOCAL_SYNC_KEYS_FIELD};
#[cfg(windows)]
use storage::save_chunked_credentials_with;
use storage::{
    is_unchanged_commit_error, load_desktop_credentials_readonly_with,
    load_keyring_credentials_with, read_legacy_credentials_file_checked,
    remove_legacy_credentials_file, sync_capture_read_error_code, sync_io_error_code,
    vault_account_kind,
};
use sync::{
    apply_sync_credentials_root, capture_sync_credentials_with, install_sync_write_gate,
    sync_access_error, validate_sync_key,
};
use worker::{CredentialWorker, WorkerRequest};

#[cfg(target_os = "macos")]
const LEGACY_CREDS_DIR: &str = env!("OPENLESS_BUILD_LEGACY_DIR");
const LEGACY_CREDS_FILE: &str = "credentials.json";

#[cfg(target_os = "macos")]
const INTERACTIVE_READ_TIMEOUT: Duration = Duration::from_secs(60);
#[cfg(target_os = "macos")]
const STEADY_READ_TIMEOUT: Duration = Duration::from_secs(15);
#[cfg(target_os = "macos")]
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);

#[cfg(windows)]
const STEADY_READ_TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(windows)]
const WRITE_TIMEOUT: Duration = Duration::from_secs(12);

#[cfg(windows)]
const KEYRING_READ_RETRY_ATTEMPTS: usize = 4;
#[cfg(windows)]
const KEYRING_READ_RETRY_BACKOFF_MS: u64 = 60;

static CREDENTIAL_WORKER: CredentialWorker = CredentialWorker::new("openless-credential-vault");

#[derive(Default)]
struct CredentialCache {
    root: Option<Arc<CredsRoot>>,
    revocation: u64,
    token_rejected: bool,
}
static CREDENTIALS_CACHE: OnceLock<Mutex<CredentialCache>> = OnceLock::new();
static LAST_VAULT_READ_ERROR: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static LAST_VAULT_READ_ERROR_LOGGED: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static SYNC_WRITE_GATE: OnceLock<
    Mutex<Option<Arc<openless_core::credentials::SyncWriteGate>>>,
> = OnceLock::new();

static SINGLE_ITEM_MIGRATION_ATTEMPTED: AtomicBool = AtomicBool::new(false);
static VAULT_SOURCE_LOGGED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq, Eq)]
enum LegacyProbeState {
    NotChecked,
    Empty,
    Migrated,
}

static LEGACY_KEYRING_PROBE: OnceLock<Mutex<LegacyProbeState>> = OnceLock::new();

#[cfg(target_os = "macos")]
static MACOS_SINGLE_ITEM_VAULT: OnceLock<Mutex<macos_vault::SingleItemVault>> = OnceLock::new();

#[cfg(target_os = "macos")]
fn macos_single_item_vault() -> &'static Mutex<macos_vault::SingleItemVault> {
    MACOS_SINGLE_ITEM_VAULT.get_or_init(|| Mutex::new(Default::default()))
}

fn read_deadline() -> Instant {
    #[cfg(target_os = "macos")]
    {
        // Allow longer time when macOS startup is displaying the Keychain prompt screen.
        let timeout = if openless_ui::startup::times()[openless_ui::startup::Step::Host as usize]
            .is_none()
        {
            INTERACTIVE_READ_TIMEOUT
        } else {
            STEADY_READ_TIMEOUT
        };
        Instant::now() + timeout
    }
    #[cfg(windows)]
    {
        Instant::now() + STEADY_READ_TIMEOUT
    }
}

fn write_deadline() -> Instant {
    Instant::now() + WRITE_TIMEOUT
}

fn credentials_cache() -> &'static Mutex<CredentialCache> {
    CREDENTIALS_CACHE.get_or_init(Mutex::default)
}

fn cached_credentials() -> Option<Arc<CredsRoot>> {
    credentials_cache().lock().root.clone()
}

fn legacy_probe_state() -> &'static Mutex<LegacyProbeState> {
    LEGACY_KEYRING_PROBE.get_or_init(|| Mutex::new(LegacyProbeState::NotChecked))
}

fn last_vault_read_error_slot() -> &'static Mutex<Option<String>> {
    LAST_VAULT_READ_ERROR.get_or_init(|| Mutex::new(None))
}

fn last_vault_read_error_logged_slot() -> &'static Mutex<Option<String>> {
    LAST_VAULT_READ_ERROR_LOGGED.get_or_init(|| Mutex::new(None))
}

fn store_credentials_cache(root: &CredsRoot) -> Arc<CredsRoot> {
    let mut next = root.clone();
    let snapshot = {
        let mut cache = credentials_cache().lock();
        if cache.token_rejected {
            write_marketplace_github_token(&mut next, None);
        }
        let snapshot = Arc::new(next);
        cache.root = Some(Arc::clone(&snapshot));
        snapshot
    };
    clear_vault_read_error();
    snapshot
}

fn invalidate_credentials_cache() {
    credentials_cache().lock().root = None;
    #[cfg(target_os = "macos")]
    macos_single_item_vault().lock().invalidate_primary();
}

fn record_vault_read_failure(error: &anyhow::Error) {
    let message = redacted_vault_error_message(error).to_string();
    let code = sync_capture_read_error_code(error);
    *last_vault_read_error_slot().lock() = Some(message.clone());
    let mut logged = last_vault_read_error_logged_slot().lock();
    if logged.as_deref() != Some(code) {
        log::warn!("[vault] credential read failed code={code}");
        *logged = Some(code.to_string());
    }
}

fn clear_vault_read_error() {
    *last_vault_read_error_slot().lock() = None;
    *last_vault_read_error_logged_slot().lock() = None;
}

fn sync_write_gate() -> Option<Arc<openless_core::credentials::SyncWriteGate>> {
    SYNC_WRITE_GATE
        .get_or_init(|| Mutex::new(None))
        .lock()
        .clone()
}

fn require_sync_exclusive(permit: &openless_core::credentials::ExclusivePermit) -> Result<()> {
    let gate = sync_write_gate()
        .ok_or_else(|| anyhow!("encrypted sync credential gate is not bound"))?;
    if !permit.belongs_to(&gate) {
        anyhow::bail!("encrypted sync credential lease belongs to another gate");
    }
    Ok(())
}

fn credentials_path() -> Result<PathBuf> {
    #[cfg(target_os = "macos")]
    let root =
        PathBuf::from(std::env::var_os("HOME").context("HOME not set")?).join(LEGACY_CREDS_DIR);
    #[cfg(windows)]
    let root = super::data_dir()?;
    Ok(root.join(LEGACY_CREDS_FILE))
}

fn keyring_entry_for(account: &str) -> Result<keyring::Entry> {
    keyring::Entry::new(CredentialsVault::SERVICE_NAME, account)
        .context("open system credential vault")
}

fn log_vault_source_once(source: &'static str) {
    if !VAULT_SOURCE_LOGGED.swap(true, Ordering::SeqCst) {
        log::info!("[vault] credential source: {source}");
    }
}

fn remove_legacy_credentials_file_best_effort() {
    let Ok(path) = credentials_path() else {
        return;
    };
    if let Err(error) = remove_legacy_credentials_file(&path) {
        let code = error
            .chain()
            .find_map(|cause| cause.downcast_ref::<std::io::Error>())
            .map(|io| sync_io_error_code(io.kind()))
            .unwrap_or("io_other");
        log::warn!("[vault] remove legacy credentials file failed code={code}");
    }
}

fn delete_keyring_password(account: &str) {
    let _ = keyring_entry_for(account).and_then(|entry| {
        entry
            .delete_credential()
            .context("delete system credential vault entry")
    });
}

fn remove_legacy_keyring_credentials() {
    for account in CredentialAccount::all() {
        delete_keyring_password(account.keyring_account());
    }
}

fn remove_sync_secret_native(
    account: &openless_core::credentials::SyncSecretAccount,
) -> Result<()> {
    match keyring_entry_for(account.as_str())?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => anyhow::bail!("could not remove encrypted sync key from system credential store"),
    }
}

#[cfg(target_os = "macos")]
fn get_keyring_password_native(account: &str) -> Result<Option<String>> {
    let _startup_read = openless_ui::startup::reading_keychain();
    log::info!(
        "[vault-access] macOS native read kind={}",
        vault_account_kind(account)
    );

    if account == KEYRING_SINGLE_CREDENTIALS_ACCOUNT {
        return macos_keychain::read_primary();
    }

    match keyring_entry_for(account)?.get_password() {
        Ok(value) => Ok(Some(value)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(anyhow!(error)).context("read system credential vault"),
    }
}

#[cfg(windows)]
fn get_keyring_password_native(account: &str, request: Option<&WorkerRequest>) -> Result<Option<String>> {
    let mut attempt = 0usize;
    loop {
        if request.is_some_and(WorkerRequest::is_expired) {
            return Err(worker::timeout_unchanged_error().into());
        }
        match keyring_entry_for(account)?.get_password() {
            Ok(value) => return Ok(Some(value)),
            Err(keyring::Error::NoEntry) => return Ok(None),
            Err(error) => {
                let retryable = matches!(error, keyring::Error::PlatformFailure(_));
                attempt += 1;
                if !retryable || attempt >= KEYRING_READ_RETRY_ATTEMPTS {
                    return Err(anyhow!(error)).context("read system credential vault");
                }
                let code = storage::sync_keyring_error_code(&error).unwrap_or("keyring_other");
                log::warn!(
                    "[vault] transient credential read failed kind={} code={} attempt={attempt}/{KEYRING_READ_RETRY_ATTEMPTS}",
                    vault_account_kind(account),
                    code
                );
                let backoff = Duration::from_millis(KEYRING_READ_RETRY_BACKOFF_MS * attempt as u64);
                let sleep_for = match request.and_then(WorkerRequest::remaining) {
                    Some(remaining) if !remaining.is_zero() => backoff.min(remaining),
                    Some(_) => return Err(worker::timeout_unchanged_error().into()),
                    None if request.is_some() => return Err(worker::timeout_unchanged_error().into()),
                    None => backoff,
                };
                std::thread::sleep(sleep_for);
            }
        }
    }
}

fn get_keyring_password(account: &str, request: Option<&WorkerRequest>) -> Result<Option<String>> {
    #[cfg(target_os = "macos")]
    {
        let _ = request;
        if account == KEYRING_SINGLE_CREDENTIALS_ACCOUNT {
            return macos_single_item_vault()
                .lock()
                .read_credentials(&mut get_keyring_password_native);
        }
        get_keyring_password_native(account)
    }
    #[cfg(windows)]
    {
        get_keyring_password_native(account, request)
    }
}

fn set_keyring_password_native(account: &str, value: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    if account == KEYRING_SINGLE_CREDENTIALS_ACCOUNT {
        return macos_keychain::write_primary(value);
    }
    keyring_entry_for(account)?
        .set_password(value)
        .context("write system credential vault")
}

fn set_keyring_password(account: &str, value: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    if account == KEYRING_SINGLE_CREDENTIALS_ACCOUNT {
        return macos_single_item_vault().lock().write_credentials(
            value,
            &mut get_keyring_password_native,
            &mut set_keyring_password_native,
        );
    }
    set_keyring_password_native(account, value)
}

fn set_keyring_password_for_migration(account: &str, value: &str) -> Result<()> {
    if SINGLE_ITEM_MIGRATION_ATTEMPTED.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    set_keyring_password(account, value)
}

#[cfg(target_os = "macos")]
fn bootstrap_macos_credentials() -> Result<String> {
    let root = load_desktop_credentials_readonly_with(
        get_keyring_password_native,
        || {
            let path = credentials_path()?;
            read_legacy_credentials_file_checked(&path)
        },
        false,
    )?;
    serde_json::to_string(&root).context("encode macOS credential envelope")
}

#[cfg(target_os = "macos")]
fn read_sync_secret_raw(
    account: &openless_core::credentials::SyncSecretAccount,
    _request: &WorkerRequest,
) -> Result<Option<openless_core::SecretValue>> {
    macos_single_item_vault().lock().read_sync_secret(
        account,
        &mut get_keyring_password_native,
        &mut set_keyring_password_native,
    )
}

#[cfg(windows)]
fn read_sync_secret_raw(
    account: &openless_core::credentials::SyncSecretAccount,
    request: &WorkerRequest,
) -> Result<Option<openless_core::SecretValue>> {
    get_keyring_password(account.as_str(), Some(request))?
        .map(|raw| {
            let value = openless_core::SecretValue::new(raw);
            validate_sync_key(&value)?;
            Ok(value)
        })
        .transpose()
}

#[cfg(target_os = "macos")]
fn write_sync_secret_raw(
    account: &openless_core::credentials::SyncSecretAccount,
    value: &openless_core::SecretValue,
) -> Result<()> {
    macos_single_item_vault().lock().write_sync_secret(
        account,
        value,
        bootstrap_macos_credentials,
        &mut get_keyring_password_native,
        &mut set_keyring_password_native,
    )
}

#[cfg(windows)]
fn write_sync_secret_raw(
    account: &openless_core::credentials::SyncSecretAccount,
    value: &openless_core::SecretValue,
) -> Result<()> {
    set_keyring_password(account.as_str(), value.expose_secret())
}

#[cfg(target_os = "macos")]
fn remove_sync_secret_raw(account: &openless_core::credentials::SyncSecretAccount) -> Result<()> {
    macos_single_item_vault().lock().remove_sync_secret(
        account,
        &mut get_keyring_password_native,
        &mut set_keyring_password_native,
        |_| remove_sync_secret_native(account),
    )
}

#[cfg(windows)]
fn remove_sync_secret_raw(account: &openless_core::credentials::SyncSecretAccount) -> Result<()> {
    remove_sync_secret_native(account)
}

fn load_keyring_credentials(request: Option<&WorkerRequest>) -> Result<Option<CredsRoot>> {
    load_keyring_credentials_with(
        |account| get_keyring_password(account, request),
        set_keyring_password_for_migration,
        cfg!(target_os = "macos"),
        log_vault_source_once,
    )
}

fn load_legacy_keyring_credentials_for_update(
    request: Option<&WorkerRequest>,
) -> Result<CredsRoot> {
    let mut root = CredsRoot::default();
    for account in CredentialAccount::all() {
        let legacy_account = account.keyring_account();
        match get_keyring_password(legacy_account, request) {
            Ok(Some(value)) => write_account(&mut root, *account, Some(value)),
            Ok(None) => {}
            Err(error) => return Err(error.context("read legacy vault account")),
        }
    }
    Ok(clean_credentials(&root))
}

fn migrate_legacy_sources_for_update(request: &WorkerRequest) -> Result<CredsRoot> {
    let path = credentials_path()?;
    if let Some(legacy) = read_legacy_credentials_file_checked(&path)? {
        let mut migrated = legacy;
        migrate_channels(&mut migrated);
        save_credentials_on_worker(&migrated, request)?;
        let persisted = cached_credentials()
            .map(|root| (*root).clone())
            .unwrap_or(migrated);
        remove_legacy_keyring_credentials();
        return Ok(persisted);
    }

    if *legacy_probe_state().lock() != LegacyProbeState::NotChecked {
        return Ok(CredsRoot::default());
    }

    let legacy_vault = load_legacy_keyring_credentials_for_update(Some(request))?;
    if !legacy_vault_has_credentials(&legacy_vault) {
        *legacy_probe_state().lock() = LegacyProbeState::Empty;
        return Ok(CredsRoot::default());
    }

    let mut migrated = legacy_vault;
    migrate_channels(&mut migrated);
    save_credentials_on_worker(&migrated, request)?;
    *legacy_probe_state().lock() = LegacyProbeState::Migrated;
    let persisted = cached_credentials()
        .map(|root| (*root).clone())
        .unwrap_or(migrated);
    remove_legacy_keyring_credentials();
    Ok(persisted)
}

fn load_credentials_for_recovery_readonly(request: &WorkerRequest) -> Result<CredsRoot> {
    let mut root = load_desktop_credentials_readonly_with(
        |account| get_keyring_password(account, Some(request)),
        || {
            let path = credentials_path()?;
            read_legacy_credentials_file_checked(&path)
        },
        cfg!(target_os = "macos"),
    )?;
    migrate_channels(&mut root);
    Ok(root)
}

fn load_credentials_for_sync_binding_with<T>(
    readonly_required: bool,
    readonly: impl FnOnce() -> Result<T>,
    ordinary: impl FnOnce() -> Result<T>,
) -> Result<T> {
    if readonly_required {
        readonly()
    } else {
        ordinary()
    }
}

fn load_credentials_readonly_into_cache_with(
    loader: impl FnOnce() -> Result<CredsRoot>,
) -> Result<Arc<CredsRoot>> {
    if let Some(cached) = cached_credentials() {
        return Ok(cached);
    }
    match loader() {
        Ok(mut root) => {
            migrate_channels(&mut root);
            Ok(store_credentials_cache(&root))
        }
        Err(error) => {
            record_vault_read_failure(&error);
            Err(error)
        }
    }
}

fn load_credentials_for_update_unbound(request: &WorkerRequest) -> Result<Arc<CredsRoot>> {
    match load_keyring_credentials(Some(request)) {
        Ok(Some(mut root)) => {
            remove_legacy_credentials_file_best_effort();
            migrate_channels(&mut root);
            Ok(store_credentials_cache(&root))
        }
        Ok(None) => match migrate_legacy_sources_for_update(request) {
            Ok(mut root) => {
                migrate_channels(&mut root);
                Ok(store_credentials_cache(&root))
            }
            Err(error) => {
                record_vault_read_failure(&error);
                Err(error)
            }
        },
        Err(error) => {
            record_vault_read_failure(&error);
            Err(error)
        }
    }
}

fn load_credentials_on_worker(request: &WorkerRequest) -> Result<Arc<CredsRoot>> {
    if let Some(cached) = cached_credentials() {
        return Ok(cached);
    }
    if request.is_expired() {
        return Err(worker::timeout_unchanged_error().into());
    }
    load_credentials_for_sync_binding_with(
        sync_write_gate().is_some(),
        || load_credentials_readonly_into_cache_with(|| load_credentials_for_recovery_readonly(request)),
        || load_credentials_for_update_unbound(request),
    )
}

fn finish_credential_write(root: &CredsRoot, outcome: Result<()>) -> Result<()> {
    match outcome {
        Ok(()) => {
            store_credentials_cache(root);
            Ok(())
        }
        Err(error) => {
            if !is_unchanged_commit_error(&error) {
                invalidate_credentials_cache();
            }
            Err(error)
        }
    }
}

fn save_credentials_on_worker(root: &CredsRoot, request: &WorkerRequest) -> Result<()> {
    let mut cleaned = clean_credentials(root);
    let current_revision = cached_credentials()
        .map(|cached| cached.metadata_revision)
        .unwrap_or(0);
    if cleaned.metadata_revision <= current_revision {
        cleaned.metadata_revision = current_revision.saturating_add(1);
    }
    let json = Zeroizing::new(
        serde_json::to_string(&cleaned)
            .map_err(|_| anyhow::Error::new(VaultCommitFailure::Unchanged))?,
    );

    let outcome = request.commit(
        || {
            #[cfg(target_os = "macos")]
            {
                set_keyring_password(KEYRING_SINGLE_CREDENTIALS_ACCOUNT, &json)
            }
            #[cfg(windows)]
            {
                save_chunked_credentials_with(
                    &json,
                    |account| get_keyring_password(account, None),
                    set_keyring_password,
                    |account| {
                        delete_keyring_password(account);
                        Ok(())
                    },
                )
            }
        },
        invalidate_credentials_cache,
    );

    if request.was_expired() {
        invalidate_credentials_cache();
        return outcome;
    }

    finish_credential_write(&cleaned, outcome)?;
    remove_legacy_credentials_file_best_effort();
    Ok(())
}

fn mutate_credentials_with(
    gate: Option<Arc<openless_core::credentials::SyncWriteGate>>,
    origin: openless_core::credentials::ChangeOrigin,
    load: impl FnOnce() -> Result<CredsRoot>,
    update: impl FnOnce(&mut CredsRoot) -> Result<bool>,
    persist: impl FnOnce(&CredsRoot) -> Result<()>,
) -> Result<()> {
    let was_unbound = gate.is_none();
    let permit = gate
        .map(|gate| gate.begin_mutation())
        .transpose()
        .map_err(sync_access_error)?;
    if was_unbound && sync_write_gate().is_some() {
        return Err(sync_access_error(
            openless_core::cloud_sync_e2ee_documents::DocumentError::SourceChanged,
        ));
    }
    let prepared = (|| -> Result<(CredsRoot, bool)> {
        let mut root = load()?;
        let changed = update(&mut root)?;
        Ok((root, changed))
    })();
    let (root, changed) = match prepared {
        Ok(result) => result,
        Err(error) => {
            if let Some(permit) = permit {
                permit.abort_unmodified().map_err(sync_access_error)?;
            }
            return Err(error);
        }
    };
    if !changed {
        if let Some(permit) = permit {
            permit.abort_unmodified().map_err(sync_access_error)?;
        }
        return Ok(());
    }
    if let Err(error) = persist(&root) {
        if is_unchanged_commit_error(&error) {
            if let Some(permit) = permit {
                permit.abort_unmodified().map_err(sync_access_error)?;
            }
        }
        return Err(error);
    }
    if let Some(permit) = permit {
        permit.commit(origin).map_err(sync_access_error)?;
    }
    Ok(())
}

fn mutate_credentials_on_worker(
    origin: openless_core::credentials::ChangeOrigin,
    request: &WorkerRequest,
    update: impl FnOnce(&mut CredsRoot) -> Result<bool>,
) -> Result<()> {
    mutate_credentials_with(
        sync_write_gate(),
        origin,
        || load_credentials_on_worker(request).map(|root| (*root).clone()),
        update,
        |root| save_credentials_on_worker(root, request),
    )
}

fn read_credentials_async<T: Send + 'static>(
    project: impl FnOnce(&CredsRoot) -> Result<T> + Send + 'static,
) -> BoxFuture<'static, Result<T>> {
    if let Some(root) = cached_credentials() {
        return Box::pin(async move { project(&root) });
    }
    CREDENTIAL_WORKER.run_async(read_deadline(), move |request| {
        let root = load_credentials_on_worker(request)?;
        project(&root)
    })
}

fn mutate_credentials_async(
    origin: openless_core::credentials::ChangeOrigin,
    update: impl FnOnce(&mut CredsRoot) -> Result<bool> + Send + 'static,
) -> BoxFuture<'static, Result<()>> {
    CREDENTIAL_WORKER.run_async(write_deadline(), move |request| {
        mutate_credentials_on_worker(origin, request, update)
    })
}

fn marketplace_token_is_rejected() -> bool {
    credentials_cache().lock().token_rejected
}

fn invalidate_marketplace_token_process_local() {
    let mut cache = credentials_cache().lock();
    cache.revocation = cache.revocation.wrapping_add(1);
    cache.token_rejected = true;
    if let Some(current) = cache.root.as_mut() {
        write_marketplace_github_token(Arc::make_mut(current), None);
    }
}

fn set_marketplace_token_with(
    submitted_at: u64,
    gate: Option<Arc<openless_core::credentials::SyncWriteGate>>,
    value: &str,
    load: impl FnOnce() -> Result<CredsRoot>,
    persist: impl FnOnce(&CredsRoot) -> Result<()>,
) -> Result<()> {
    if credentials_cache().lock().revocation != submitted_at {
        return Err(anyhow!("marketplace login was superseded"));
    }
    mutate_credentials_with(
        gate,
        openless_core::credentials::ChangeOrigin::LocalOnly,
        load,
        |root| {
            write_marketplace_github_token(root, Some(value.to_string()));
            Ok(true)
        },
        |root| {
            persist(root)?;
            // Publication and revocation use the same lock. A delayed write
            // must not resurrect the token after a later sign-out.
            let mut cache = credentials_cache().lock();
            if cache.revocation == submitted_at {
                cache.token_rejected = false;
                if let Some(current) = cache.root.as_mut() {
                    write_marketplace_github_token(Arc::make_mut(current), Some(value.to_owned()));
                }
            }
            Ok(())
        },
    )
}

fn remove_marketplace_token_with(
    gate: Option<Arc<openless_core::credentials::SyncWriteGate>>,
    load: impl FnOnce() -> Result<CredsRoot>,
    persist: impl FnOnce(&CredsRoot) -> Result<()>,
) -> Result<()> {
    mutate_credentials_with(
        gate,
        openless_core::credentials::ChangeOrigin::LocalOnly,
        load,
        |root| {
            write_marketplace_github_token(root, None);
            Ok(true)
        },
        persist,
    )
}

pub struct CredentialsVault;

impl CredentialsVault {
    pub const SERVICE_NAME: &'static str = crate::build_identity::BUNDLE_ID;

    pub(crate) fn bind_sync_gate(
        gate: Arc<openless_core::credentials::SyncWriteGate>,
    ) -> Result<()> {
        let mut installed = SYNC_WRITE_GATE.get_or_init(|| Mutex::new(None)).lock();
        install_sync_write_gate(&mut installed, gate)
    }

    pub(crate) fn export_sync_credentials_readonly_async(
    ) -> BoxFuture<'static, Result<openless_core::credentials::SyncCredentials>> {
        CREDENTIAL_WORKER.run_async(read_deadline(), move |request| {
            anyhow::ensure!(
                sync_write_gate().is_some(),
                "encrypted sync credential gate is not bound"
            );
            capture_sync_credentials_with(|| {
                let root = load_credentials_readonly_into_cache_with(|| {
                    load_credentials_for_recovery_readonly(request)
                })?;
                Ok((*root).clone())
            })
        })
    }

    pub(crate) fn export_sync_credentials_async(
        permit: openless_core::credentials::ExclusivePermit,
    ) -> BoxFuture<'static, Result<openless_core::credentials::SyncCredentials>> {
        CREDENTIAL_WORKER.run_async(read_deadline(), move |request| {
            require_sync_exclusive(&permit)?;
            capture_sync_credentials_with(|| {
                load_credentials_on_worker(request).map(|root| (*root).clone())
            })
        })
    }

    pub(crate) fn replace_sync_credentials_async(
        snapshot: openless_core::credentials::SyncCredentials,
        permit: openless_core::credentials::ExclusivePermit,
    ) -> BoxFuture<'static, Result<()>> {
        CREDENTIAL_WORKER.run_async(write_deadline(), move |request| {
            require_sync_exclusive(&permit)?;
            let current = load_credentials_on_worker(request)?;
            let replacement = apply_sync_credentials_root(&current, &snapshot)?;
            save_credentials_on_worker(&replacement, request)
        })
    }

    pub(crate) fn read_sync_secret_async(
        account: openless_core::credentials::SyncSecretAccount,
    ) -> BoxFuture<'static, Result<Option<openless_core::SecretValue>>> {
        CREDENTIAL_WORKER.run_async(read_deadline(), move |request| {
            read_sync_secret_raw(&account, request)
        })
    }

    pub(crate) fn write_sync_secret_async(
        account: openless_core::credentials::SyncSecretAccount,
        value: openless_core::SecretValue,
    ) -> BoxFuture<'static, Result<()>> {
        CREDENTIAL_WORKER.run_async(write_deadline(), move |request| {
            validate_sync_key(&value)?;
            if let Some(existing) = read_sync_secret_raw(&account, request)? {
                if existing == value {
                    return Ok(());
                }
                anyhow::bail!("refusing to replace an existing encrypted sync key binding");
            }
            request.commit(
                || {
                    write_sync_secret_raw(&account, &value)?;
                    let stored = read_sync_secret_raw(&account, request)?
                        .context("encrypted sync key write could not be verified")?;
                    anyhow::ensure!(
                        stored == value,
                        "encrypted sync key write verification failed"
                    );
                    Ok(())
                },
                invalidate_credentials_cache,
            )
        })
    }

    pub(crate) fn remove_sync_secret_async(
        account: openless_core::credentials::SyncSecretAccount,
    ) -> BoxFuture<'static, Result<()>> {
        CREDENTIAL_WORKER.run_async(write_deadline(), move |request| {
            request.commit(
                || remove_sync_secret_raw(&account),
                invalidate_credentials_cache,
            )
        })
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn last_read_error() -> Option<String> {
        last_vault_read_error_slot().lock().clone()
    }

    #[cfg(target_os = "macos")]
    pub fn retire_macos_local_asr() -> Result<()> {
        if let Some(root) = cached_credentials() {
            let mut metadata = credential_metadata(&root);
            if !metadata.retire_asr_providers(crate::build_identity::RETIRED_ASR_PROVIDERS) {
                return Ok(());
            }
        }
        CREDENTIAL_WORKER.run_sync(write_deadline(), |request| {
            mutate_credentials_on_worker(
                openless_core::credentials::ChangeOrigin::LocalOnly,
                request,
                |root| {
                    let mut metadata = credential_metadata(root);
                    let changed = metadata
                        .retire_asr_providers(crate::build_identity::RETIRED_ASR_PROVIDERS);
                    if changed {
                        apply_credential_metadata(root, metadata)?;
                    }
                    Ok(changed)
                },
            )
        })
    }

    pub(crate) fn sync_active_asr_provider_sync(provider: &str) -> Result<()> {
        if let Some(root) = cached_credentials() {
            if root.active.asr == provider || resolved_active_asr_provider(&root) == provider {
                return Ok(());
            }
        }
        let provider = provider.to_string();
        CREDENTIAL_WORKER.run_sync(write_deadline(), move |request| {
            let current = load_credentials_on_worker(request)?;
            if current.active.asr == provider
                || resolved_active_asr_provider(&current) == provider
            {
                return Ok(());
            }
            mutate_credentials_on_worker(
                openless_core::credentials::ChangeOrigin::User,
                request,
                move |root| {
                    if root.active.asr == provider
                        || resolved_active_asr_provider(root) == provider
                    {
                        return Ok(false);
                    }
                    let mut metadata = credential_metadata(root);
                    let revision = metadata.revision();
                    metadata
                        .select_active_provider(openless_core::ProviderSlot::Asr, provider)
                        .map_err(anyhow::Error::new)?;
                    if metadata.revision() == revision {
                        return Ok(false);
                    }
                    apply_credential_metadata(root, metadata)?;
                    Ok(true)
                },
            )
        })
    }

    pub(crate) fn load_metadata_async(
    ) -> BoxFuture<'static, Result<openless_core::CredentialMetadata>> {
        read_credentials_async(|root| {
            let metadata = credential_metadata(root);
            #[cfg(target_os = "macos")]
            let metadata = metadata.retired_asr_view(crate::build_identity::RETIRED_ASR_PROVIDERS);
            Ok(metadata)
        })
    }

    pub(crate) fn save_metadata_async(
        metadata: openless_core::CredentialMetadata,
    ) -> BoxFuture<'static, Result<()>> {
        #[cfg(target_os = "macos")]
        let metadata = metadata.retired_asr_view(crate::build_identity::RETIRED_ASR_PROVIDERS);
        mutate_credentials_async(
            openless_core::credentials::ChangeOrigin::User,
            move |root| {
                apply_credential_metadata(root, metadata)?;
                Ok(true)
            },
        )
    }

    pub(crate) fn channel_has_secrets_async(
        kind: ChannelKind,
        id: String,
    ) -> BoxFuture<'static, Result<bool>> {
        read_credentials_async(move |root| Ok(channel_has_secrets(root, kind, &id)))
    }

    pub(crate) fn configuration_snapshot_async(
        include_omni: bool,
        preferences: openless_core::UserPreferences,
    ) -> BoxFuture<'static, Result<CredentialConfigurationSnapshot>> {
        read_credentials_async(move |root| {
            Ok(configuration_snapshot_from_root(
                root,
                include_omni,
                &preferences,
            ))
        })
    }

    pub(crate) fn get_async(
        account: CredentialAccount,
    ) -> BoxFuture<'static, Result<Option<String>>> {
        read_credentials_async(move |root| Ok(lookup_account(root, account)))
    }

    pub(crate) fn set_async(
        account: CredentialAccount,
        value: String,
    ) -> BoxFuture<'static, Result<()>> {
        mutate_credentials_async(
            openless_core::credentials::ChangeOrigin::User,
            move |root| {
                write_account(root, account, (!value.is_empty()).then_some(value));
                Ok(true)
            },
        )
    }

    pub(crate) fn remove_async(account: CredentialAccount) -> BoxFuture<'static, Result<()>> {
        mutate_credentials_async(
            openless_core::credentials::ChangeOrigin::User,
            move |root| {
                write_account(root, account, None);
                Ok(true)
            },
        )
    }

    pub(crate) fn get_for_asr_provider_async(
        id: String,
        account: CredentialAccount,
    ) -> BoxFuture<'static, Result<Option<String>>> {
        read_credentials_async(move |root| {
            Ok(lookup_account_for(
                root,
                &id,
                &root.active.llm,
                &root.omni.active,
                account,
            ))
        })
    }

    pub(crate) fn set_for_asr_provider_async(
        id: String,
        account: CredentialAccount,
        value: String,
    ) -> BoxFuture<'static, Result<()>> {
        mutate_credentials_async(
            openless_core::credentials::ChangeOrigin::User,
            move |root| {
                let active = root.active.asr.clone();
                root.active.asr = id;
                write_account(root, account, (!value.is_empty()).then_some(value));
                root.active.asr = active;
                Ok(true)
            },
        )
    }

    pub(crate) fn get_for_llm_provider_async(
        id: String,
        account: CredentialAccount,
    ) -> BoxFuture<'static, Result<Option<String>>> {
        read_credentials_async(move |root| {
            Ok(lookup_account_for(
                root,
                &root.active.asr,
                &id,
                &root.omni.active,
                account,
            ))
        })
    }

    pub(crate) fn set_for_llm_provider_async(
        id: String,
        account: CredentialAccount,
        value: String,
    ) -> BoxFuture<'static, Result<()>> {
        mutate_credentials_async(
            openless_core::credentials::ChangeOrigin::User,
            move |root| {
                let active = root.active.llm.clone();
                root.active.llm = id;
                write_account(root, account, (!value.is_empty()).then_some(value));
                root.active.llm = active;
                Ok(true)
            },
        )
    }

    pub(crate) fn get_for_omni_provider_async(
        id: String,
        account: CredentialAccount,
    ) -> BoxFuture<'static, Result<Option<String>>> {
        read_credentials_async(move |root| lookup_omni_account(root, &id, account))
    }

    pub(crate) fn set_for_omni_provider_async(
        id: String,
        account: CredentialAccount,
        value: String,
    ) -> BoxFuture<'static, Result<()>> {
        mutate_credentials_async(
            openless_core::credentials::ChangeOrigin::User,
            move |root| {
                write_omni_account(root, &id, account, (!value.is_empty()).then_some(value))?;
                Ok(true)
            },
        )
    }

    pub(crate) fn get_llm_protocol_option_async(
        id: Option<String>,
        account: String,
    ) -> BoxFuture<'static, Result<Option<String>>> {
        read_credentials_async(move |root| {
            let target = id.as_deref().unwrap_or(&root.active.llm);
            match root.providers.llm.get(target) {
                Some(entry) => Ok(entry.protocol_option_ref(&account)?.clone()),
                None => Ok(None),
            }
        })
    }

    pub(crate) fn set_llm_protocol_option_async(
        id: Option<String>,
        account: String,
        value: String,
    ) -> BoxFuture<'static, Result<()>> {
        let mut config = openless_core::llm_protocol::LlmProtocolConfig::default();
        if let Err(error) = config.apply(&account, &value) {
            return Box::pin(async move { Err(error.into()) });
        }
        mutate_credentials_async(
            openless_core::credentials::ChangeOrigin::User,
            move |root| {
                let target = id.unwrap_or_else(|| root.active.llm.clone());
                let entry = root.providers.llm.entry(target).or_default();
                *entry.protocol_option(&account)? =
                    (!value.trim().is_empty()).then(|| value.trim().to_string());
                entry.channel.lastTest = None;
                Ok(true)
            },
        )
    }

    pub(crate) fn get_llm_extra_headers_json_async(
        id: Option<String>,
    ) -> BoxFuture<'static, Result<Option<String>>> {
        read_credentials_async(move |root| match id.as_deref() {
            Some(provider) => llm_extra_headers_json(root, provider),
            None => active_llm_extra_headers_json(root),
        })
    }

    pub(crate) fn set_llm_extra_headers_json_async(
        id: Option<String>,
        value: String,
    ) -> BoxFuture<'static, Result<()>> {
        let headers = match parse_extra_headers_json(&value) {
            Ok(headers) => headers,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        mutate_credentials_async(
            openless_core::credentials::ChangeOrigin::User,
            move |root| {
                let target = id.unwrap_or_else(|| root.active.llm.clone());
                set_llm_extra_headers_for_provider_in_root(root, &target, headers);
                Ok(true)
            },
        )
    }

    pub(crate) fn get_llm_temperature_string_async(
        id: Option<String>,
    ) -> BoxFuture<'static, Result<Option<String>>> {
        read_credentials_async(move |root| {
            Ok(match id.as_deref() {
                Some(provider) => llm_temperature_string(root, provider),
                None => active_llm_temperature_string(root),
            })
        })
    }

    pub(crate) fn set_llm_temperature_async(
        id: Option<String>,
        value: String,
    ) -> BoxFuture<'static, Result<()>> {
        let temperature = match parse_llm_temperature(&value) {
            Ok(temperature) => temperature,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        mutate_credentials_async(
            openless_core::credentials::ChangeOrigin::User,
            move |root| {
                let target = id.unwrap_or_else(|| root.active.llm.clone());
                set_llm_temperature_for_provider_in_root(root, &target, temperature);
                Ok(true)
            },
        )
    }

    pub(crate) fn get_llm_context_window_async(
        id: Option<String>,
    ) -> BoxFuture<'static, Result<Option<String>>> {
        read_credentials_async(move |root| {
            let target = id.as_deref().unwrap_or(&root.active.llm);
            Ok(llm_context_window(root, target))
        })
    }

    pub(crate) fn set_llm_context_window_async(
        id: Option<String>,
        value: String,
    ) -> BoxFuture<'static, Result<()>> {
        let minutes = match openless_core::llm_protocol::parse_context_limit(&value) {
            Ok(minutes) => minutes,
            Err(error) => return Box::pin(async move { Err(error.into()) }),
        };
        mutate_credentials_async(
            openless_core::credentials::ChangeOrigin::User,
            move |root| {
                let target = id.unwrap_or_else(|| root.active.llm.clone());
                Ok(set_llm_context_window_for_provider_in_root(
                    root, &target, minutes,
                ))
            },
        )
    }

    pub(crate) fn get_omni_realtime_options_json_async(
        id: Option<String>,
    ) -> BoxFuture<'static, Result<Option<String>>> {
        read_credentials_async(move |root| {
            let target = id.as_deref().unwrap_or(&root.omni.active);
            omni_realtime_options_json(root, target)
        })
    }

    pub(crate) fn set_omni_realtime_options_async(
        id: Option<String>,
        value: String,
    ) -> BoxFuture<'static, Result<()>> {
        let options = match parse_omni_realtime_options(&value) {
            Ok(options) => options,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        mutate_credentials_async(
            openless_core::credentials::ChangeOrigin::User,
            move |root| {
                let target = id.unwrap_or_else(|| root.omni.active.clone());
                set_omni_realtime_options_in_root(root, &target, options);
                Ok(true)
            },
        )
    }

    pub(crate) fn get_omni_extra_headers_json_async(
        id: Option<String>,
    ) -> BoxFuture<'static, Result<Option<String>>> {
        read_credentials_async(move |root| match id.as_deref() {
            Some(provider) => omni_extra_headers_json(root, provider),
            None => active_omni_extra_headers_json(root),
        })
    }

    pub(crate) fn set_omni_extra_headers_json_async(
        id: Option<String>,
        value: String,
    ) -> BoxFuture<'static, Result<()>> {
        mutate_credentials_async(
            openless_core::credentials::ChangeOrigin::User,
            move |root| {
                let target = id.unwrap_or_else(|| root.omni.active.clone());
                let headers = parse_omni_extra_headers_for_provider(root, &target, &value)?;
                root.omni
                    .providers
                    .entry(target)
                    .or_default()
                    .extraHeaders = (!headers.is_empty()).then_some(headers);
                Ok(true)
            },
        )
    }

    pub(crate) fn get_omni_temperature_string_async(
        id: Option<String>,
    ) -> BoxFuture<'static, Result<Option<String>>> {
        read_credentials_async(move |root| {
            Ok(match id.as_deref() {
                Some(provider) => omni_temperature_string(root, provider),
                None => active_omni_temperature_string(root),
            })
        })
    }

    pub(crate) fn set_omni_temperature_async(
        id: Option<String>,
        value: String,
    ) -> BoxFuture<'static, Result<()>> {
        let temperature = match parse_llm_temperature(&value) {
            Ok(temperature) => temperature,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        mutate_credentials_async(
            openless_core::credentials::ChangeOrigin::User,
            move |root| {
                let target = id.unwrap_or_else(|| root.omni.active.clone());
                root.omni
                    .providers
                    .entry(target)
                    .or_default()
                    .temperature = temperature;
                Ok(true)
            },
        )
    }

    pub(crate) fn get_marketplace_github_token_async(
    ) -> BoxFuture<'static, Result<Option<String>>> {
        if marketplace_token_is_rejected() {
            return Box::pin(async { Ok(None) });
        }
        read_credentials_async(|root| {
            if marketplace_token_is_rejected() {
                return Ok(None);
            }
            Ok(lookup_marketplace_github_token(root))
        })
    }

    pub(crate) fn set_marketplace_github_token_async(
        value: String,
    ) -> BoxFuture<'static, Result<()>> {
        if value.trim().is_empty() {
            return Self::remove_marketplace_github_token_async();
        }
        let submitted_at = credentials_cache().lock().revocation;
        CREDENTIAL_WORKER.run_async(write_deadline(), move |request| {
            set_marketplace_token_with(
                submitted_at, sync_write_gate(),
                &value,
                || load_credentials_on_worker(request).map(|root| (*root).clone()),
                |root| save_credentials_on_worker(root, request),
            )
        })
    }

    pub(crate) fn remove_marketplace_github_token_async() -> BoxFuture<'static, Result<()>> {
        invalidate_marketplace_token_process_local();
        CREDENTIAL_WORKER.run_async(write_deadline(), move |request| {
            remove_marketplace_token_with(
                sync_write_gate(),
                || load_credentials_on_worker(request).map(|root| (*root).clone()),
                |root| save_credentials_on_worker(root, request),
            )
        })
    }

    pub(crate) fn get_cloud_sync_custom_token_async(
    ) -> BoxFuture<'static, Result<Option<String>>> {
        read_credentials_async(|root| Ok(lookup_cloud_sync_custom_token(root)))
    }

    pub(crate) fn set_cloud_sync_custom_token_async(
        value: String,
    ) -> BoxFuture<'static, Result<()>> {
        mutate_credentials_async(
            openless_core::credentials::ChangeOrigin::User,
            move |root| {
                write_cloud_sync_custom_token(
                    root,
                    (!value.trim().is_empty()).then_some(value),
                );
                Ok(true)
            },
        )
    }

    pub(crate) fn remove_cloud_sync_custom_token_async() -> BoxFuture<'static, Result<()>> {
        mutate_credentials_async(
            openless_core::credentials::ChangeOrigin::User,
            |root| {
                write_cloud_sync_custom_token(root, None);
                Ok(true)
            },
        )
    }

    pub(crate) fn get_web_search_config_async() -> BoxFuture<'static, Result<Option<String>>> {
        read_credentials_async(|root| Ok(root.web_search.clone()))
    }

    pub(crate) fn set_web_search_config_async(value: String) -> BoxFuture<'static, Result<()>> {
        if !value.is_empty()
            && serde_json::from_str::<openless_core::web_search::WebSearchConfig>(&value).is_err()
        {
            return Box::pin(async {
                Err(openless_core::BackendError::new(
                    openless_core::BackendErrorCode::InvalidArgument,
                    "invalid web search configuration",
                )
                .into())
            });
        }
        mutate_credentials_async(
            openless_core::credentials::ChangeOrigin::User,
            move |root| {
                root.web_search = (!value.is_empty()).then_some(value);
                Ok(true)
            },
        )
    }

    pub(crate) fn get_deepseek_suite_config_async() -> BoxFuture<'static, Result<Option<String>>> {
        read_credentials_async(|root| Ok(root.deepseek_suite.clone()))
    }

    pub(crate) fn set_deepseek_suite_config_async(value: String) -> BoxFuture<'static, Result<()>> {
        if !value.is_empty() {
            if let Err(error) = openless_core::deepseek_suite::DeepSeekSuiteConfig::parse(&value) {
                return Box::pin(async move { Err(error.into()) });
            }
        }
        mutate_credentials_async(
            openless_core::credentials::ChangeOrigin::User,
            move |root| {
                root.deepseek_suite = (!value.is_empty()).then_some(value);
                Ok(true)
            },
        )
    }
}
