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

/// Stable lowercase keys keep existing app-icon cache entries and instance names usable.
fn cache_key(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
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
#[cfg_attr(target_os = "macos", path = "../../../platforms/macos/host/src/asr/mod.rs")]
#[cfg_attr(target_os = "windows", path = "../../../platforms/windows/host/src/asr/mod.rs")]
mod asr;
#[cfg_attr(target_os = "macos", path = "../../../platforms/macos/host/src/audio_mute.rs")]
#[cfg_attr(target_os = "windows", path = "../../../platforms/windows/host/src/audio_mute.rs")]
mod audio_mute;
#[cfg_attr(
    target_os = "macos",
    path = "../../../platforms/macos/host/src/host_document/mod.rs"
)]
#[cfg_attr(
    target_os = "windows",
    path = "../../../platforms/windows/host/src/host_document/mod.rs"
)]
mod host_document;
#[cfg_attr(target_os = "macos", path = "../../../platforms/macos/host/src/hotkey.rs")]
#[cfg_attr(target_os = "windows", path = "../../../platforms/windows/host/src/hotkey.rs")]
mod hotkey;
#[cfg_attr(target_os = "macos", path = "../../../platforms/macos/host/src/insertion.rs")]
#[cfg_attr(target_os = "windows", path = "../../../platforms/windows/host/src/insertion.rs")]
mod insertion;
#[cfg_attr(target_os = "macos", path = "../../../platforms/macos/host/src/issue1266_debug.rs")]
#[cfg_attr(
    target_os = "windows",
    path = "../../../platforms/windows/host/src/issue1266_debug.rs"
)]
mod issue1266_debug;
#[cfg_attr(target_os = "macos", path = "../../../platforms/macos/host/src/permissions.rs")]
#[cfg_attr(target_os = "windows", path = "../../../platforms/windows/host/src/permissions.rs")]
mod permissions;
#[cfg_attr(target_os = "macos", path = "../../../platforms/macos/host/src/selection.rs")]
#[cfg_attr(target_os = "windows", path = "../../../platforms/windows/host/src/selection.rs")]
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
#[cfg(windows)]
#[path = "../../../platforms/windows/host/src/windows_ime_profile.rs"]
mod windows_ime_profile;
#[cfg(target_os = "windows")]
#[path = "../../../platforms/windows/host/src/windows_ime_protocol.rs"]
mod windows_ime_protocol;
#[cfg(target_os = "windows")]
#[path = "../../../platforms/windows/host/src/windows_ime_session.rs"]
mod windows_ime_session;

use openless_core::polish::CodexOAuthCredentials;
use openless_core::{
    BackendConfig, BackendRepositories, HotkeyStatus, OpenLessBackend, net,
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
    let requested = openless_core::parse_cli_intent(&std::env::args().collect::<Vec<_>>());
    let Some(_instance) = instance::own(&root, messages.clone(), requested)? else {
        return Ok(());
    };
    let main_thread = std::thread::current().id();
    let sender = messages.clone();
    let result = openless_ui::bootstrap(messages, move || {
        let _entered = desktop_host::runtime::handle().enter();
        connect(root, main_thread, sender, inbox)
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
