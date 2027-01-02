//! The only desktop composition root. Resolve one platform and inject it into one core.
#![forbid(unsafe_code)]
#[cfg(all(test, target_os = "macos"))]
mod tests;
#[cfg(target_os = "linux")]
use openless_os_linux as os;
#[cfg(target_os = "macos")]
use openless_os_macos as os;
#[cfg(target_os = "windows")]
use openless_os_windows as os;

use openless_adapter_credentials::Vault;
use openless_adapter_marketplace as market;
use openless_adapter_providers::{
    Cloud, HttpsDownloads, LocalModels, Package, SherpaEngine, WebSearch,
};
use openless_adapter_storage::Storage;
use openless_adapter_sync::{SyncAdapter, WebDav};
#[cfg(all(test, target_os = "macos"))]
use openless_application::facade::*;
use openless_application::{LaunchOptions, ports::*};
use openless_credentials_contract::{SecretPurpose, SecureItems};
use openless_desktop_host::{self as host, Connected, Host, Profile};
use openless_desktop_services::{Actions, Diagnostics, Remote, Updates};
use openless_domain_knowledge::StyleArchive;
use openless_domain_remote::PinVerifier;
use openless_lifecycle_contract::*;
use std::sync::Arc;

const VERSION: &str = env!("CARGO_PKG_VERSION");
type Result<T> = std::result::Result<T, &'static str>;

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(reason) => {
            host::report_startup_failure(reason);
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(3)
        .enable_all()
        .build()
        .map_err(|_| "executor")?;
    let _active = rt.enter();
    let profile = Profile::resolve()?;
    let instance = Arc::new(os::Instance::under(&profile.data));
    let args = std::env::args().collect::<Vec<_>>();
    let Some(intent) = rt
        .block_on(openless_domain_lifecycle::dispatch_cli(&*instance, &args))
        .map_err(|_| "instance")?
    else {
        return Ok(());
    };
    if intent == CliIntent::Quit {
        return Ok(());
    }
    let shell = host::shell()?;
    let requests = shell.events().map_err(|_| "desktop event channel")?;
    let launched = rt.spawn(launch(
        profile,
        instance,
        shell,
        intent,
        Arc::new(os::Keychain),
    ));
    let result = host::run(requests, launched);
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    os::remove_tray();
    drop(_active);
    rt.shutdown_timeout(std::time::Duration::from_secs(2));
    result
}

fn storage(
    profile: &Profile,
    items: Arc<dyn SecureItems>,
    vault: Arc<Vault>,
) -> Result<Arc<Storage>> {
    let (adopt, read) = (vault.clone(), vault.clone());
    let mut storage = Storage::open(
        &profile.data,
        &profile.legacy,
        &profile.identity,
        items,
        vault,
        Arc::new(move |p, v| adopt.clone().adopt_input(p, v)),
        Arc::new(move |id, v| read.clone().read_provider(id, v)),
    )
    .map_err(|_| "profile database")?;
    if let Some(path) = &profile.legacy_credentials {
        storage = storage.with_legacy_credentials(path.clone());
    }
    #[cfg(target_os = "macos")]
    let storage = storage.with_heic_decoder(Arc::new(os::history_heic_preview));
    Ok(Arc::new(storage))
}

async fn launch(
    profile: Profile,
    instance: Arc<os::Instance>,
    shell: Arc<host::Shell>,
    intent: CliIntent,
    items: Arc<dyn SecureItems>,
) -> Result<Connected> {
    let (ports, options, host) = assemble(profile, instance, shell, items)?;
    let seed = options.epoch.get();
    let core = openless_application::launch(ports, options, intent)
        .await
        .map_err(|e| {
            eprintln!("OpenLess startup failed ({e:?})");
            "application services"
        })?
        .ok_or("instance ownership lost")?;
    host.diagnostics.core_ready();
    Ok(Connected { core, host, seed })
}

fn assemble(
    profile: Profile,
    instance: Arc<os::Instance>,
    shell: Arc<host::Shell>,
    items: Arc<dyn SecureItems>,
) -> Result<(CorePorts, LaunchOptions, Host)> {
    let isolated = profile.isolated;
    let document = Arc::new(os::Document::new(host::Editor));
    let diagnostics = Diagnostics::new(isolated, document.clone());
    #[cfg(target_os = "macos")]
    let diagnostics = diagnostics.with_hotkey_retry(os::retry_hotkeys);
    let diagnostics = Arc::new(diagnostics);

    let identity = &profile.identity;
    let vault = Arc::new(Vault::new(identity, items.clone()));
    let store = storage(&profile, items.clone(), vault.clone())?;
    diagnostics.storage_ready();
    let directories = profile.directories(&store)?;
    let cloud = Cloud::new(vault.clone())
        .map_err(|_| "provider transport")?
        .with_accounts(identity, items.clone());
    let models = Arc::new(
        LocalModels::open(
            profile.data.join("model-index"),
            directories.roots().map_err(|_| "model directories")?,
            vec![Package::sherpa_qwen(), Package::sherpa_zipformer()],
            Arc::new(HttpsDownloads::new().map_err(|_| "model transport")?),
            Arc::new(SherpaEngine::new(None)),
        )
        .map_err(|_| "model catalog")?,
    );
    let styles = Arc::new(StyleArchive);
    let market_settings = store.clone();
    let marketplace = Arc::new(
        market::Client::new(
            Arc::new(market::transport().map_err(|_| "marketplace transport")?),
            vault.clone(),
            vault.reference(SecretPurpose::Marketplace),
            styles.clone(),
        )
        .map_err(|_| "marketplace")?
        .with_marketplace_base_url(
            move || market_settings.marketplace_base_url(),
            option_env!("OPENLESS_MARKETPLACE_BASE_URL"),
        ),
    );
    let dav = WebDav::new(vault.clone(), vault.reference(SecretPurpose::SyncAccount))
        .map_err(|_| "sync transport")?;
    let disclosure = host::sync_disclosure()?.revision;
    let sync = Arc::new(SyncAdapter::new(
        store.clone(),
        vault.clone(),
        vault.reference(SecretPurpose::SyncDevice),
        disclosure,
        dav,
    ));
    let attachments = Arc::new(os::Attachments::default());
    let actions = Actions::default();
    #[cfg(target_os = "macos")]
    let actions = actions.with_search_paths(os::agent_search_paths());
    let actions = Arc::new(actions);
    let audio = Arc::new(os::audio::audio(None));
    #[cfg(target_os = "macos")]
    let updates = Arc::new(Updates::new(VERSION, isolated, os::UPDATE_TARGET, {
        let cache = profile.cache.clone();
        move |archive| os::install_update(archive, &cache)
    }));
    #[cfg(not(target_os = "macos"))]
    let updates = Arc::new(Updates::manual(VERSION, isolated, host::UPDATE_TARGET));
    let releases = updates.policy().map_err(|_| "signed update policy")?;
    let ports = CorePorts {
        storage: StoragePorts {
            migration: store.clone(),
            preferences: store.clone(),
            credentials: vault.clone(),
            channels: store.clone(),
            knowledge: store.clone(),
            history: store.clone(),
            recordings: store.clone(),
        },
        inference: InferencePorts {
            transport: Arc::new(cloud),
            models: models.clone(),
            local: models.clone(),
        },
        dictation: DictationPorts {
            effects: Arc::new(host::Capture::new(
                profile.cache.join("debug-audio"),
                #[cfg(target_os = "macos")]
                Some(Box::new(os::Controls(document.clone()))),
                #[cfg(not(target_os = "macos"))]
                None,
            )),
            microphone: audio.clone(),
            reference: audio.clone(),
            playback: audio,
            hotkeys: Arc::new(os::input().clone()),
            document: document.clone(),
            delivery: document.clone(),
            clipboard: Arc::new(host::Editor),
            foreground: document,
        },
        assistance: AssistancePorts {
            attachments: attachments.clone(),
            search: Arc::new(WebSearch::with_vault(vault.clone()).map_err(|_| "search transport")?),
            execution: actions.clone(),
            health: actions.clone(),
            remote: Arc::new(
                Remote::new(isolated)
                    .with_identity(items, identity.to_owned())
                    .with_clock(Arc::new(host::DeviceClock)),
            ),
            pairing: Arc::new(PinVerifier(vault)),
        },
        lifecycle: LifecyclePorts {
            diagnostics: diagnostics.clone(),
            clock: Arc::new(host::DeviceClock),
            permissions: Arc::new(os::Installation),
            startup: host::startup(&profile)?,
            windows: shell.clone(),
            tray: shell.clone(),
            notifications: shell,
            instance: Arc::new(host::Instance(instance)),
            updates: updates.clone(),
            installer: updates,
        },
        exchange: ExchangePorts {
            sync_settings: store,
            sync: sync.clone(),
            styles,
            marketplace: marketplace.clone(),
            login: marketplace,
        },
    };
    let epoch = std::num::NonZeroU64::new(getrandom::u64().map_err(|_| "system randomness")?)
        .ok_or("empty epoch")?;
    let options = LaunchOptions {
        catalog: host::catalog(host::PLATFORM)?,
        platform: host::PLATFORM,
        defaults: host::defaults(),
        disclosure,
        version: VERSION.into(),
        releases,
        spawn: Arc::new(|task| {
            tokio::spawn(task);
        }),
        epoch,
    };
    Ok((
        ports,
        options,
        Host {
            directories,
            isolated,
            attachments,
            actions,
            grant_model: Box::new(move |id, path| {
                models.grant(id, path).map_err(|_| "model directory")
            }),
            diagnostics,
        },
    ))
}
