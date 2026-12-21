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

#[path = "../../../platforms/shared/filesystem.rs"]
mod filesystem;
#[path = "../../../platforms/shared/live_settings.rs"]
mod live_settings;

#[cfg_attr(
    target_os = "macos",
    path = "../../../platforms/macos/host/src/activity_app_icons.rs"
)]
#[cfg_attr(
    target_os = "windows",
    path = "../../../platforms/windows/host/src/activity_app_icons.rs"
)]
mod activity_app_icons;
#[cfg_attr(
    target_os = "macos",
    path = "../../../platforms/macos/host/src/asr/mod.rs"
)]
#[cfg_attr(
    target_os = "windows",
    path = "../../../platforms/windows/host/src/asr/mod.rs"
)]
mod asr;
#[cfg_attr(
    target_os = "macos",
    path = "../../../platforms/macos/host/src/host_document/mod.rs"
)]
#[cfg_attr(
    target_os = "windows",
    path = "../../../platforms/windows/host/src/host_document/mod.rs"
)]
mod host_document;
#[cfg_attr(
    target_os = "macos",
    path = "../../../platforms/macos/host/src/hotkey.rs"
)]
#[cfg_attr(
    target_os = "windows",
    path = "../../../platforms/windows/host/src/hotkey.rs"
)]
mod hotkey;
#[cfg_attr(
    target_os = "macos",
    path = "../../../platforms/macos/host/src/insertion/mod.rs"
)]
#[cfg_attr(
    target_os = "windows",
    path = "../../../platforms/windows/host/src/insertion/mod.rs"
)]
mod insertion_native;
mod insertion;
#[cfg_attr(
    target_os = "macos",
    path = "../../../platforms/macos/host/src/issue1266_debug.rs"
)]
#[cfg_attr(
    target_os = "windows",
    path = "../../../platforms/windows/host/src/issue1266_debug.rs"
)]
mod issue1266_debug;
#[cfg(target_os = "macos")]
use openless_macos::permissions;
#[cfg(windows)]
use openless_windows::permissions;
#[cfg_attr(
    target_os = "macos",
    path = "../../../platforms/macos/host/src/selection.rs"
)]
#[cfg_attr(
    target_os = "windows",
    path = "../../../platforms/windows/host/src/selection.rs"
)]
mod selection;
#[cfg_attr(
    target_os = "macos",
    path = "../../../platforms/macos/host/src/unicode_keystroke.rs"
)]
#[cfg_attr(
    target_os = "windows",
    path = "../../../platforms/windows/host/src/unicode_keystroke.rs"
)]
mod unicode_keystroke;

#[cfg(target_os = "macos")]
#[path = "../../../platforms/macos/host/src/ax.rs"]
mod ax;
#[cfg(target_os = "macos")]
#[path = "../../../platforms/macos/host/src/browser_scene/mod.rs"]
mod browser_scene;
#[cfg(target_os = "macos")]
#[path = "../../../platforms/macos/host/src/event_tap.rs"]
mod event_tap;
#[cfg(target_os = "macos")]
#[path = "../../../platforms/macos/host/src/macos_dictation_key.rs"]
mod macos_dictation_key;
#[cfg(target_os = "macos")]
#[path = "../../../platforms/macos/host/src/macos_mic_mode.rs"]
mod macos_mic_mode;
#[cfg(target_os = "macos")]
#[path = "../../../platforms/macos/host/src/macos_streaming_input.rs"]
mod macos_streaming_input;

#[cfg(target_os = "windows")]
#[path = "../../../platforms/windows/host/src/windows_ime_ipc.rs"]
mod windows_ime_ipc;
#[cfg(target_os = "windows")]
#[path = "../../../platforms/windows/host/src/windows_ime_session.rs"]
mod windows_ime_session;

use openless_core::polish::CodexOAuthCredentials;
use openless_core::{
    net, shared_types as types, BackendConfig, BackendRepositories, HotkeyStatus, OpenLessBackend,
};
use openless_desktop_host::{capsule::capsule_style_menu, vocab_card_placement};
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
    openless_ui::startup::begin();
    diagnostics::init()?;
    filesystem::install();
    openless_remote_tls::install_tls_crypto_provider();
    let root = persistence::data_dir()?;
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
    // The instance lock has established there is no live session to cancel.
    if requested == Some(openless_core::CliIntent::CancelDictation) {
        return Ok(());
    }
    let main_thread = std::thread::current().id();
    let sender = messages.clone();
    let result = openless_ui::bootstrap(messages, requested, move || {
        let _entered = desktop_host::runtime::handle().enter();
        connect(root, main_thread, sender, inbox)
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
    let profile = build_identity::platform_profile();
    let config = BackendConfig {
        data_dir: root.clone(),
        cache_dir: root.join("cache"),
        home_dir: std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .map(Into::into),
        platform_profile: profile.clone(),
        locale: openless_ui::system_language(),
        resource_dir: None,
    };
    let gate = openless_core::cloud_sync_e2ee_store::gate::open_for_data_dir(&root)?;
    let repositories = BackendRepositories::open_persistent(&root, &profile)?;
    if !gate.recovery_required()? {
        net::set_use_system_proxy(repositories.preferences.get().use_system_proxy);
    }
    let notify = messages.clone();
    use openless_core::usage_ledger::{UsageLedger, UsageRecorder};
    let usage = UsageLedger::at_data_dir(&root)
        .and_then(|ledger| {
            UsageRecorder::start_with_change_listener(Arc::new(ledger), move || {
                let _ = notify.try_send(HostMessage::UsageChanged);
            })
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
        Arc::default(),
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
    Ok(Desktop {
        core,
        platform,
        inbox,
        messages,
    })
}
