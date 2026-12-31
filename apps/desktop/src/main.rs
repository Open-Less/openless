#![cfg_attr(windows, windows_subsystem = "windows")]

mod build_identity;
mod capsule_picker;
mod combo_hotkey;
mod core_adapters;
mod credential_store;
mod desktop_host;
mod native_open;
mod device_watch;
mod diagnostics;
mod dictation_references;
mod instance;
mod mouse_dictation;
mod persistence;
mod recorder;
mod remote_server;
mod shortcuts;
mod side_aware_combo;
mod startup;

/// Stable lowercase keys keep existing app-icon cache entries and instance names usable.
fn cache_key(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
mod update_source;
mod updates;
#[cfg(windows)]
mod vocabulary_position;

mod filesystem {
    pub(super) fn install() {
        use openless_adapters_storage::filesystem;
        filesystem::install();
        openless_core::dictation_references::install_hidden_file_creator(
            filesystem::create_hidden_private_file,
        );
    }
}

#[cfg_attr(target_os = "macos", path = "activity_app_icons/macos.rs")]
#[cfg_attr(windows, path = "activity_app_icons/windows.rs")]
mod activity_app_icons;
#[cfg_attr(target_os = "macos", path = "asr/macos/mod.rs")]
#[cfg_attr(windows, path = "asr/windows/mod.rs")]
mod asr;
#[cfg(target_os = "macos")]
mod browser_scene;
mod hang_diagnostics;
mod host_document;
#[cfg_attr(target_os = "macos", path = "hotkey/macos.rs")]
#[cfg_attr(windows, path = "hotkey/windows.rs")]
mod hotkey;
mod insertion;
#[cfg_attr(target_os = "macos", path = "selection/macos.rs")]
#[cfg_attr(windows, path = "selection/windows.rs")]
mod selection;

#[cfg(target_os = "macos")]
use openless_macos::{ax, event_tap, microphone_mode as macos_mic_mode, permissions};
#[cfg(windows)]
use openless_windows::permissions;

use openless_core::polish::CodexOAuthCredentials;
use openless_core::{
    net, shared_types as types, BackendConfig, BackendRepositories, HotkeyStatus, OpenLessBackend,
};
use openless_desktop_host::capsule::capsule_style_menu;
#[cfg(windows)]
use openless_desktop_host::vocab_card_placement;
use openless_ui::{Desktop, HostMessage};
use parking_lot::Mutex;
use persistence::{CredentialAccount, CredentialsSnapshot, CredentialsVault};
use std::sync::Arc;
use types::{CredentialsStatus, UserPreferences};

const FOUNDRY_LOCAL_PROVIDER_ID: &str = "foundry-local-whisper";

fn main() -> anyhow::Result<()> {
    if let Some(engine) = openless_asr_supervisor::requested_worker() {
        filesystem::install();
        openless_remote_tls::install_tls_crypto_provider();
        std::process::exit(match engine.as_str() {
            #[cfg(windows)]
            "sherpa" => openless_sherpa_engine::worker::run_worker(),
            #[cfg(windows)]
            "foundry" => asr::local::foundry_runtime::run_worker(),
            #[cfg(target_os = "macos")]
            "mac-local" => asr::local::experimental::run_worker(),
            _ => 2,
        });
    }
    let requested = openless_core::parse_cli_intent(&std::env::args().collect::<Vec<_>>());
    if requested == Some(openless_core::CliIntent::ToggleQa) {
        anyhow::bail!(openless_core::qa_service::VOICE_QUESTIONS_UNAVAILABLE);
    }
    openless_core::startup::begin();
    diagnostics::init()?;
    filesystem::install();
    openless_remote_tls::install_tls_crypto_provider();
    let app_paths = persistence::layout::app_paths();
    let root = app_paths.data_dir.clone();
    std::fs::create_dir_all(&root)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .thread_name("openless-worker")
        .enable_all()
        .build()?;
    let _enter = runtime.enter();
    desktop_host::runtime::install(runtime.handle().clone());
    let (messages, inbox) = async_channel::bounded(256);
    let Some(_instance) = instance::own(&root, messages.clone(), requested)? else {
        return Ok(());
    };
    // Only after holding the single-instance lock may we sweep leftover update
    // installers, so a second instance never deletes an installer's payload.
    #[cfg(windows)]
    crate::updates::cleanup_stale_installers_once();
    // The instance lock has established there is no live session to cancel.
    if requested == Some(openless_core::CliIntent::CancelDictation) {
        return Ok(());
    }
    // Storage migration and legacy cache/copy cleanup run only after holding the
    // single-instance lock and before local store, repositories or logs open.
    let data_root = persistence::migration::prepare_desktop_storage(app_paths)?;
    let _fallback_data_lock = if data_root != root {
        // Migration fell back to the legacy data root: hold its flock without
        // re-creating the single-instance endpoint/window a second time.
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(data_root.join("desktop.lock"))?;
        file.try_lock()
            .map_err(|error| anyhow::anyhow!("legacy data root is locked: {error}"))?;
        Some(file)
    } else {
        None
    };
    let main_thread = std::thread::current().id();
    let sender = messages.clone();
    let result = openless_ui::bootstrap(messages, requested, move || {
        let _entered = desktop_host::runtime::handle().enter();
        connect(data_root, main_thread, sender, inbox)
    });
    crate::insertion::flush_pending_clipboard_restore();
    drop(_enter);
    runtime.shutdown_timeout(std::time::Duration::from_secs(3));
    result
}

fn connect(
    root: std::path::PathBuf,
    main_thread: std::thread::ThreadId,
    messages: async_channel::Sender<HostMessage>,
    inbox: async_channel::Receiver<HostMessage>,
) -> anyhow::Result<Desktop> {
    openless_host_profiles::platform_policy::install()?;
    let profile = build_identity::platform_profile();
    let app_paths = persistence::layout::app_paths();
    let config = BackendConfig {
        data_dir: root.clone(),
        cache_dir: app_paths.cache_dir.clone(),
        home_dir: Some(app_paths.home_dir.clone()),
        platform_profile: profile.clone(),
        locale: openless_ui::system_language(),
        resource_dir: None,
    };
    let gate = openless_core::local_store::gate::open_for_data_dir(&root)?;
    let repositories = BackendRepositories::open_persistent(&root, &profile)?;
    if !gate.recovery_required()? {
        net::set_use_system_proxy(repositories.preferences.get().use_system_proxy);
    }
    let notify = messages.clone();
    use openless_core::usage_ledger::{UsageLedger, UsageRecorder};
    let usage = UsageLedger::at_data_dir(&root)
        .and_then(|ledger| {
            let changed = openless_desktop_host::usage::listener(move || {
                let notify = notify.clone();
                async move { notify.send(HostMessage::UsageChanged).await.is_ok() }
            });
            UsageRecorder::start_with_change_listener(Arc::new(ledger), changed)
        })
        .map_err(|error| log::warn!("usage recorder: {error}"))
        .ok()
        .map(Arc::new);
    let slot = core_adapters::backend_slot();
    let host = desktop_host::AppHandle::new(slot.clone(), messages.clone());
    let app = core_adapters::app_handle_slot();
    *app.lock() = Some(host.clone());
    let status = Arc::new(Mutex::new(HotkeyStatus::for_profile(&profile)));
    let mut deps = core_adapters::backend_dependencies(
        app,
        slot.clone(),
        repositories.preferences.clone(),
        usage,
        status.clone(),
    );
    deps.github_identity = Default::default();
    deps.mobile_product_whitelist = false;
    deps.marketplace_config = Some(openless_core::MarketplaceConfig::production());
    let core = Arc::new(OpenLessBackend::new_with_repositories(
        config,
        deps,
        repositories,
    )?);
    // The installer may have run under another account. Reconcile this
    // user's persisted speech-service preference on the startup worker,
    // after recovery and before accepting dictation or settings changes.
    #[cfg(windows)]
    if core.ensure_runtime_ready().is_ok() {
        if let Err(error) = openless_windows::ime_profile::apply(
            &openless_core::settings::WindowsKeyboardRuntimeTarget::from(&core.get_preferences()),
        ) {
            log::warn!("Could not apply the speech service setting on startup: {error}");
        }
    }
    *slot.lock() = Some(Arc::downgrade(&core));
    let platform = Arc::new(shortcuts::Platform::new(host, status, main_thread));
    core.bind_restore_runtime_effects(platform.clone())?;
    #[cfg(target_os = "macos")]
    native_open::install_permission_guides_early(&core);
    #[cfg(target_os = "macos")]
    core_adapters::spawn_startup_microphone_prompt(core.clone());
    Ok(Desktop {
        core,
        platform,
        inbox,
        messages,
    })
}
