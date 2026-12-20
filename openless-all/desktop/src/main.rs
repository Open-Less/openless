#![cfg_attr(windows, windows_subsystem = "windows")]

mod build_identity;
mod capsule_picker;
mod combo_hotkey;
mod core_adapters;
mod credential_store;
mod desktop_host;
mod device_watch;
mod diagnostics;
mod dictation_references;
mod instance;
mod mouse_dictation;
mod output;
mod persistence;
mod qa_adapter;
mod recorder;
mod remote_server;
mod shortcut_binding;
mod shortcuts;
mod side_aware_combo;
mod startup;
mod update_source;
mod updates;
#[cfg(windows)]
mod vocabulary_position;

mod live_settings;

mod platform_host;
pub(crate) use platform_host::*;

use openless_core::polish::CodexOAuthCredentials;
use openless_core::{
    BackendConfig, BackendRepositories, HotkeyStatus, OpenLessBackend, net, polish,
    shared_types as types,
};
use openless_desktop_host::{
    capsule::capsule_style_menu, global_hotkey_runtime, vocab_card_placement,
};
use openless_ui::{Desktop, HostMessage};
use parking_lot::Mutex;
use persistence::{CredentialAccount, CredentialsSnapshot, CredentialsVault};
use std::sync::Arc;
use types::{CredentialsStatus, UserPreferences};

const FOUNDRY_LOCAL_PROVIDER_ID: &str = "foundry-local-whisper";

fn request_microphone_from_foreground(
    app: &desktop_host::AppHandle,
) -> permissions::PermissionStatus {
    #[cfg(target_os = "macos")]
    {
        if permissions::check_microphone() == permissions::PermissionStatus::Granted {
            return permissions::PermissionStatus::Granted;
        }
        if permissions::check_microphone() == permissions::PermissionStatus::Denied {
            clear_bundle_quarantine();
            reset_tcc_service("Microphone", "guided authorization retry");
        }
    }
    let _ = app
        .messages
        .try_send(HostMessage::Action(openless_core::HostAction::FocusMain));
    #[cfg(target_os = "macos")]
    std::thread::sleep(std::time::Duration::from_millis(120));
    permissions::request_microphone()
}

fn main() -> anyhow::Result<()> {
    openless_ui::startup::begin();
    diagnostics::init()?;
    openless_host_filesystem::install();
    openless_desktop_host::remote_server::tls_crypto::install_tls_crypto_provider();
    let paths = persistence::resolve_paths()?;
    let root = paths.data_dir.clone();
    std::fs::create_dir_all(&root)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .thread_name("openless-worker")
        .enable_all()
        .build()?;
    let _enter = runtime.enter();
    desktop_host::runtime::install(runtime.handle().clone());
    let (messages, inbox) = async_channel::bounded(256);
    let requested = openless_core::parse_cli_intent(&std::env::args().collect::<Vec<_>>());
    let Some(_instance) = instance::own(&root, messages.clone(), requested)? else {
        return Ok(());
    };
    let main_thread = std::thread::current().id();
    let sender = messages.clone();
    let result = openless_ui::bootstrap(messages, move || {
        let _entered = desktop_host::runtime::handle().enter();
        connect(paths, main_thread, sender, inbox)
    });
    drop(_enter);
    runtime.shutdown_timeout(std::time::Duration::from_secs(3));
    result
}

#[cfg(target_os = "macos")]
pub(crate) fn clear_bundle_quarantine() {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(bundle) = exe
            .ancestors()
            .find(|path| path.extension().is_some_and(|ext| ext == "app"))
        {
            let _ = std::process::Command::new("/usr/bin/xattr")
                .arg("-cr")
                .arg(bundle)
                .status();
        }
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn reset_tcc_service(service: &str, reason: &str) {
    match std::process::Command::new("/usr/bin/tccutil")
        .args(["reset", service, build_identity::BUNDLE_ID])
        .status()
    {
        Ok(status) if status.success() => {
            log::info!("[tcc] reset {service} ({reason})");
        }
        Ok(status) => {
            log::warn!("[tcc] reset {service} ({reason}) exited with {status}");
        }
        Err(err) => {
            log::warn!("[tcc] reset {service} ({reason}) failed: {err}");
        }
    }
}

fn connect(
    paths: persistence::HostPaths,
    main_thread: std::thread::ThreadId,
    messages: async_channel::Sender<HostMessage>,
    inbox: async_channel::Receiver<HostMessage>,
) -> anyhow::Result<Desktop> {
    let profile = build_identity::platform_profile();
    let config = BackendConfig {
        data_dir: paths.data_dir.clone(),
        cache_dir: paths.cache_dir.clone(),
        home_dir: paths.home_dir.clone(),
        platform_profile: profile.clone(),
        locale: openless_ui::system_language(),
        resource_dir: None,
    };
    let gate = openless_core::cloud_sync_e2ee_store::gate::open_for_data_dir(&paths.data_dir)?;
    let repositories = BackendRepositories::open_persistent(&paths.data_dir, &profile)?;
    if !gate.recovery_required()? {
        net::set_use_system_proxy(repositories.preferences.get().use_system_proxy);
    }
    let notify = messages.clone();
    use openless_core::usage_ledger::{UsageLedger, UsageRecorder};
    let usage = UsageLedger::at_data_dir(&paths.data_dir)
        .and_then(|ledger| {
            UsageRecorder::start_with_change_listener(Arc::new(ledger), move || {
                let _ = notify.try_send(HostMessage::UsageChanged);
            })
        })
        .map_err(|error| log::warn!("usage recorder: {error}"))
        .ok()
        .map(Arc::new);
    let slot = core_adapters::backend_slot();
    let host = desktop_host::AppHandle::new(
        slot.clone(),
        messages.clone(),
        paths.config_dir.clone(),
    );
    let app = core_adapters::app_handle_slot();
    *app.lock() = Some(host.clone());
    let status = Arc::new(Mutex::new(HotkeyStatus::for_profile(&profile)));
    let mut deps = core_adapters::backend_dependencies(
        app,
        slot.clone(),
        repositories.preferences.clone(),
        usage,
        status.clone(),
        Arc::default(),
        paths.recordings_dir.clone(),
    );
    deps.marketplace_config = Some(
        openless_core::MarketplaceConfig::production().with_encrypted_sync(
            openless_core::cloud_sync_e2ee::EncryptedSyncConfig {
                service_origin: openless_core::cloud_sync_e2ee::DEFAULT_SYNC_SERVICE_ORIGIN.into(),
                app_version: env!("CARGO_PKG_VERSION").into(),
            },
        ),
    );
    let core = Arc::new(OpenLessBackend::new_with_repositories(
        config,
        deps,
        repositories,
    )?);
    *slot.lock() = Some(Arc::downgrade(&core));
    let platform = Arc::new(shortcuts::Platform::new(host, status, main_thread));
    core.bind_restore_runtime_effects(platform.clone())?;
    Ok(Desktop {
        core,
        platform,
        inbox,
        messages,
    })
}
