//! Single composition root. Native events and the CoreFacade run on separate executors.
mod effects;
mod profile;
mod resources;
mod runtime;
#[cfg(test)]
mod tests;
use openless_adapter_credentials::Vault;
use openless_adapter_marketplace as market;
use openless_adapter_providers::{
    Cloud, HttpsDownloads, LocalModels, Package, SherpaEngine, WebSearch,
};
use openless_adapter_storage::Storage;
use openless_adapter_sync::{SyncAdapter, WebDav};
use openless_application::{LaunchOptions, Platform, facade::*, ports::*};
use openless_credentials_contract::{SecretPurpose, SecureItems};
use openless_desktop_services::{Actions, Diagnostics, Remote, Updates};
use openless_domain_knowledge::StyleArchive;
use openless_domain_remote::PinVerifier;
use openless_lifecycle_contract::*;
use openless_os_macos as os;
use profile::Profile;
use std::{path::Path, sync::Arc};

const VERSION: &str = env!("CARGO_PKG_VERSION");
type Result<T> = std::result::Result<T, &'static str>;

pub fn run() -> Result<()> {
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
    let shell = Arc::new(os::Shell::new());
    let requests = shell.events().map_err(|_| "desktop event channel")?;
    let launched = rt.spawn(launch(
        profile,
        instance,
        shell,
        intent,
        Arc::new(os::Keychain),
    ));
    let result = runtime::run(requests, launched);
    os::remove_tray();
    drop(_active);
    rt.shutdown_timeout(std::time::Duration::from_secs(2));
    result
}

struct Connected {
    core: Arc<dyn CoreFacade>,
    host: effects::Host,
    seed: u64,
}

fn storage(
    data: &Path,
    legacy: &Path,
    identity: &str,
    items: Arc<dyn SecureItems>,
    vault: Arc<Vault>,
) -> Result<Arc<Storage>> {
    let (adopt, read) = (vault.clone(), vault.clone());
    let storage = Storage::open(
        data,
        legacy,
        identity,
        items,
        vault,
        Arc::new(move |p, v| adopt.clone().adopt_input(p, v)),
        Arc::new(move |id, v| read.clone().read_provider(id, v)),
    )
    .map_err(|_| "profile database")?;
    Ok(Arc::new(
        storage.with_heic_decoder(Arc::new(os::history_heic_preview)),
    ))
}

async fn launch(
    profile: Profile,
    instance: Arc<os::Instance>,
    shell: Arc<os::Shell>,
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
    shell: Arc<os::Shell>,
    items: Arc<dyn SecureItems>,
) -> Result<(CorePorts, LaunchOptions, effects::Host)> {
    let isolated = profile.isolated;
    let document = Arc::new(os::Document::new(os::Accessibility));
    let diagnostics =
        Arc::new(Diagnostics::new(isolated, document.clone()).with_hotkeys(os::listening));

    let identity = &profile.identity;
    let vault = Arc::new(Vault::new(identity, items.clone()));
    let store = storage(
        &profile.data,
        &profile.legacy,
        identity,
        items.clone(),
        vault.clone(),
    )?;
    diagnostics.storage_ready();
    let cloud = Cloud::new(vault.clone())
        .map_err(|_| "provider transport")?
        .with_accounts(identity, items.clone());
    let models = Arc::new(
        LocalModels::open(
            profile.data.join("model-index"),
            profile.roots(),
            vec![Package::sherpa_qwen(), Package::sherpa_zipformer()],
            Arc::new(HttpsDownloads::new().map_err(|_| "model transport")?),
            Arc::new(SherpaEngine::new(None)),
        )
        .map_err(|_| "model catalog")?,
    );
    let styles = Arc::new(StyleArchive);
    let marketplace = Arc::new(
        market::Client::new(
            Arc::new(market::transport().map_err(|_| "marketplace transport")?),
            vault.clone(),
            vault.reference(SecretPurpose::Marketplace),
            styles.clone(),
        )
        .map_err(|_| "marketplace")?,
    );
    let dav = WebDav::new(vault.clone(), vault.reference(SecretPurpose::SyncAccount))
        .map_err(|_| "sync transport")?;
    let disclosure = resources::DISCLOSURE;
    let sync = Arc::new(SyncAdapter::new(
        store.clone(),
        vault.clone(),
        vault.reference(SecretPurpose::SyncDevice),
        disclosure,
        dav,
    ));
    let attachments = Arc::new(os::Attachments::default());
    let actions = Arc::new(Actions::default());
    let audio = Arc::new(os::audio::audio(None));
    let updates = Arc::new(Updates::new(
        VERSION,
        isolated,
        os::UPDATE_TARGET,
        os::install_update,
    ));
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
            effects: Arc::new(os::Capture::new(
                document.clone(),
                profile.cache.join("debug-audio"),
            )),
            microphone: audio.clone(),
            reference: audio.clone(),
            playback: audio,
            hotkeys: Arc::new(os::input().clone()),
            document: document.clone(),
            delivery: document.clone(),
            clipboard: Arc::new(os::Accessibility),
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
                    .with_clock(Arc::new(os::DeviceClock)),
            ),
            pairing: Arc::new(PinVerifier(vault)),
        },
        lifecycle: LifecyclePorts {
            diagnostics: diagnostics.clone(),
            clock: Arc::new(os::DeviceClock),
            permissions: Arc::new(os::Installation),
            startup: Arc::new(os::Installation),
            windows: shell.clone(),
            tray: shell.clone(),
            notifications: shell,
            instance: Arc::new(runtime::Instance(instance)),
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
        catalog: resources::catalog()?,
        platform: Platform::MacOs,
        defaults: resources::defaults(),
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
        effects::Host {
            profile,
            attachments,
            actions,
            models,
            diagnostics,
        },
    ))
}
