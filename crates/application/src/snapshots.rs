use crate::facade::{
    lifecycle::{LifecycleState, Permission},
    marketplace::MarketplaceState,
    providers::ProviderState,
};
use crate::{Core, facade::*};
use QueryError::{InvalidQuery, Unavailable};
use openless_domain_providers::{CATALOG, Route, Stage};
use openless_history_contract::HistoryError;

fn history(error: HistoryError) -> QueryError {
    match error {
        HistoryError::InvalidChange => InvalidQuery,
        HistoryError::NotFound | HistoryError::Conflict { .. } => QueryError::ExpiredCursor,
        HistoryError::Unavailable => Unavailable,
    }
}
impl Core {
    pub async fn snapshot(&self, request: SnapshotRequest) -> Result<Snapshot, QueryError> {
        // A changed projection while awaiting a read must never be skipped by
        // the subscriber. Only projection changes advance the revision.
        loop {
            let (revision, cursor) = self.events.mark();
            let projection = self.project(request.clone()).await?;
            if self.events.current(revision, &request) {
                return Ok(Snapshot {
                    version: ContractVersion::V1,
                    revision,
                    cursor,
                    projection,
                });
            }
        }
    }
    async fn project(&self, request: SnapshotRequest) -> Result<Projection, QueryError> {
        use SnapshotRequest::*;
        let stores = &self.ports.storage;
        let local = &self.ports.inference.models;
        if !matches!(request, Lifecycle)
            && self.events.read(|s| {
                matches!(s.lifecycle, LifecycleState::MigrationFailed(_))
                    || (s.saved.is_none() && matches!(s.lifecycle, LifecycleState::ShuttingDown))
            })
        {
            return Err(Unavailable);
        }
        Ok(match request {
            RemoteService => Projection::RemoteService(
                self.ports
                    .assistance
                    .remote
                    .status()
                    .await
                    .map_err(|_| Unavailable)?,
            ),
            DictationActivity => {
                Projection::DictationActivity(self.events.read(|s| s.activity.clone()))
            }
            Standby => Projection::Standby(self.events.read(|s| s.standby)),
            Startup => Projection::Startup(self.events.read(|s| s.startup.clone())),
            ProcessingChannels => {
                let cfg = stores.channels.load().await.map_err(|_| Unavailable)?;
                let ids = |role| {
                    cfg.channels
                        .iter()
                        .filter(|c| openless_domain_history::eligible(c, role))
                        .map(|c| c.id)
                        .collect()
                };
                Projection::ProcessingChannels {
                    recognition: ids(providers::ProviderRole::Asr),
                    polish: ids(providers::ProviderRole::LanguageModel),
                }
            }
            Overview => {
                let configuration = stores.channels.load().await.map_err(|_| Unavailable)?;
                let total = stores.history.retained_count().await.map_err(history)?;
                Projection::Overview {
                    total,
                    recognition_ready: Route::new(&configuration, Stage::Recognize).is_ok(),
                    polish_ready: Route::new(&configuration, Stage::Generate).is_ok(),
                }
            }
            Lifecycle => Projection::Lifecycle(self.events.read(|s| s.lifecycle.clone())),
            Preferences => {
                Projection::Preferences(self.events.read(|v| v.saved.clone()).ok_or(Unavailable)?)
            }
            Guide => Projection::Guide(self.events.read(|s| s.guide.clone()).ok_or(Unavailable)?),
            Permissions => {
                use Permission::*;
                let mut status = vec![];
                for p in [
                    Microphone,
                    GlobalInput,
                    DocumentAccess,
                    SystemAudio,
                    Notifications,
                ] {
                    let observation =
                        openless_lifecycle_contract::PermissionManager::status(self, p).await;
                    match observation {
                        Ok(value) => status.push((p, value)),
                        Err(crate::facade::lifecycle::PlatformError::Unsupported) => {}
                        Err(_) => return Err(Unavailable),
                    }
                }
                Projection::Permissions(status)
            }
            Microphones => Projection::Microphones(
                self.ports
                    .dictation
                    .microphone
                    .microphones()
                    .map_err(|_| Unavailable)?,
            ),
            Dictation => Projection::Dictation(self.events.read(|s| s.dictation.clone())),
            Providers => Projection::Providers(ProviderState {
                configuration: stores.channels.load().await.map_err(|_| Unavailable)?,
                model_location: local
                    .browse(PageRequest {
                        after: None,
                        limit: std::num::NonZeroU16::MIN,
                    })
                    .await
                    .ok()
                    .map(|v| v.location),
            }),
            ProviderCatalog => Projection::ProviderCatalog(CATALOG.to_vec()),
            LocalModels(q) => {
                Projection::LocalModels(local.browse(q).await.map_err(|_| Unavailable)?)
            }
            StyleRuntime {
                instruction: _,
                mode: _,
                output_language,
            } => {
                let settings = self
                    .events
                    .read(|v| v.saved.as_ref().map(|s| s.settings.clone()))
                    .ok_or(Unavailable)?;
                let library = stores.knowledge.load().await.map_err(|_| Unavailable)?;
                Projection::StyleRuntime(crate::knowledge::runtime::helpers(
                    &settings.capture,
                    &library,
                    output_language.as_ref(),
                ))
            }
            Expression => {
                let profile = stores
                    .knowledge
                    .expression_profile()
                    .await
                    .map_err(|_| Unavailable)?;
                Projection::Expression(openless_domain_knowledge::expression::directions(&profile))
            }
            Knowledge => {
                let mut state = stores.knowledge.load().await.map_err(|_| Unavailable)?;
                self.offers
                    .visible(&mut state, self.ports.lifecycle.clock.monotonic());
                Projection::Knowledge(state)
            }
            UnsavedDictations => Projection::UnsavedDictations(self.unsaved()),
            RecordMaterials {
                record,
                expected_revision,
            } => Projection::RecordMaterials {
                record,
                revision: expected_revision,
                items: stores
                    .history
                    .materials(record, expected_revision)
                    .await
                    .map_err(history)?,
            },
            History => Projection::History(stores.history.state().await.map_err(history)?),
            Records(q) => Projection::Records(stores.history.search(q).await.map_err(history)?),
            Usage(q) => Projection::Usage(stores.history.usage(q).await.map_err(history)?),
            Activity(q) => Projection::Activity(stores.history.activity(q).await.map_err(history)?),
            Report(q) => Projection::Report(
                openless_domain_history::History::new(&*stores.history, &*stores.recordings)
                    .report(q, |_| None)
                    .await
                    .map_err(|e| match e {
                        openless_domain_history::Error::Store(e) => history(e),
                        _ => Unavailable,
                    })?,
            ),
            UsageReport { time, purpose } => Projection::Report(
                openless_domain_history::History::new(&*stores.history, &*stores.recordings)
                    .usage_report(time, purpose, |_| None)
                    .await
                    .map_err(|e| match e {
                        openless_domain_history::Error::Store(e) => history(e),
                        _ => Unavailable,
                    })?,
            ),
            Assist => Projection::Assist(self.events.read(|s| s.assist.clone())),
            Remote => Projection::Remote(self.events.read(|s| s.remote.clone())),
            SyncDetails => Projection::SyncDetails(
                self.ports
                    .exchange
                    .sync
                    .details()
                    .await
                    .map_err(|_| Unavailable)?,
            ),
            Sync => Projection::Sync(self.events.read(|s| s.sync.clone())),
            Marketplace => Projection::Marketplace(MarketplaceState {
                account: self
                    .ports
                    .exchange
                    .login
                    .session()
                    .await
                    .map_err(|_| Unavailable)?
                    .map(|s| s.account),
            }),
        })
    }
}
