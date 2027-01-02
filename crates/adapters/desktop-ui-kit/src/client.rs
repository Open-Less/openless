extern crate openless_facade;
use crate::std::prelude::rust_2024::*;
use crate::std::{collections::BTreeMap, future::poll_fn, sync::Arc, task::Poll};
use openless_facade::*;

#[derive(Clone)]
pub struct Client(Arc<dyn CoreFacade>);

impl Client {
    pub fn new(core: Arc<dyn CoreFacade>) -> Self {
        Self(core)
    }

    /// Keep request IDs under caller control so retries retain their identity.
    pub async fn dispatch(
        &self,
        request: RequestId,
        command: Command,
    ) -> Result<AcceptedOperation, CommandError> {
        self.0
            .submit(CommandEnvelope {
                version: ContractVersion::V1,
                request,
                command,
            })
            .await
    }

    /// Capture the query (including pagination) once per view. Recreate it on invalidation.
    pub async fn bind(
        &self,
        query: impl Fn() -> SnapshotRequest + Send + Sync + 'static,
    ) -> Result<Binding, QueryError> {
        let snapshot = self.0.snapshot(query()).await?;
        Ok(Binding {
            core: self.0.clone(),
            query: Box::new(query),
            cursor: snapshot.cursor,
            snapshot,
            stream: None,
            pending: Frame::default(),
            refresh: false,
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ClientError {
    Query(QueryError),
    /// The next call retries from the last cursor. The host schedules retry backoff.
    Disconnected,
}

#[derive(Default)]
pub struct Frame {
    pub events: Vec<CoreEvent>,
    pub meters: BTreeMap<SessionId, u16>,
    /// Clear transient presentation (meters, streaming fragments) after a gap.
    pub resynced: bool,
}

pub struct Binding {
    core: Arc<dyn CoreFacade>,
    query: Box<dyn Fn() -> SnapshotRequest + Send + Sync>,
    snapshot: Snapshot,
    // A refreshed projection can be ahead of undispatched operation or transcript events.
    cursor: EventCursor,
    stream: Option<EventStream>,
    pending: Frame,
    refresh: bool,
}

impl Binding {
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    /// Call once per display frame. Wait for the first event and drain a bounded
    /// burst without waiting for the next producer wake. Failed queries and
    /// cancelled waits preserve the batch until delivery.
    pub async fn next_frame(&mut self) -> Result<Frame, ClientError> {
        if !self.pending.resynced && !self.refresh {
            if self.stream.is_none() {
                match self.core.subscribe(self.cursor).await {
                    Ok(stream) => self.stream = Some(stream),
                    Err(SubscriptionError::ResnapshotRequired) => self.reset(),
                    Err(SubscriptionError::Unavailable) => return Err(ClientError::Disconnected),
                }
            }
            if self.stream.is_some() {
                poll_fn(|cx| {
                    for _ in 0..1024 {
                        match self.stream.as_mut().unwrap().as_mut().poll_next(cx) {
                            Poll::Pending if self.empty() => return Poll::Pending,
                            Poll::Pending => break,
                            Poll::Ready(None | Some(Err(SubscriptionError::Unavailable))) => {
                                self.stream = None;
                                if self.empty() {
                                    return Poll::Ready(Err(ClientError::Disconnected));
                                }
                                break;
                            }
                            Poll::Ready(Some(Err(SubscriptionError::ResnapshotRequired))) => {
                                self.reset();
                                break;
                            }
                            Poll::Ready(Some(Ok(event))) => {
                                if !self.accept(event) {
                                    self.reset();
                                    break;
                                }
                            }
                        }
                    }
                    if !self.pending.resynced && self.empty() {
                        cx.waker().wake_by_ref();
                        return Poll::Pending;
                    }
                    Poll::Ready(Ok(()))
                })
                .await?;
            }
        }
        if self.refresh || self.pending.resynced {
            let snapshot = self
                .core
                .snapshot((self.query)())
                .await
                .map_err(ClientError::Query)?;
            if self.pending.resynced || snapshot.cursor.epoch != self.cursor.epoch {
                self.reset();
                self.cursor = snapshot.cursor;
            }
            self.snapshot = snapshot;
            self.refresh = false;
        }
        Ok(crate::std::mem::take(&mut self.pending))
    }

    fn empty(&self) -> bool {
        self.pending.events.is_empty() && self.pending.meters.is_empty()
    }

    fn reset(&mut self) {
        self.stream = None;
        // A gap invalidates transient meter readings, but the contiguous prefix
        // can contain operation completions that a snapshot will never replay.
        self.pending.resynced = true;
        self.pending.meters.clear();
    }

    fn accept(&mut self, event: CoreEvent) -> bool {
        if event.cursor.epoch != self.cursor.epoch {
            return false;
        }
        if event.cursor.sequence <= self.cursor.sequence {
            return true;
        }
        if event.cursor.sequence.0 != self.cursor.sequence.0 + 1 {
            return false;
        }
        self.cursor = event.cursor;
        match event.payload {
            EventPayload::AudioLevel { session, per_mille } => {
                self.pending.meters.insert(session, per_mille);
            }
            _ => {
                if let EventPayload::Changed(feature) = event.payload {
                    self.refresh |= self.cursor.sequence > self.snapshot.cursor.sequence
                        && affected(&self.snapshot.projection, feature);
                }
                self.pending.events.push(event);
            }
        }
        true
    }
}

fn affected(projection: &Projection, feature: Feature) -> bool {
    matches!(
        (projection, feature),
        (
            Projection::Overview { .. },
            Feature::Providers | Feature::History
        ) | (
            Projection::Lifecycle(_)
                | Projection::Preferences(_)
                | Projection::Guide(_)
                | Projection::Permissions(_)
                | Projection::Microphones(_),
            Feature::Lifecycle
        ) | (
            Projection::Dictation(_) | Projection::DictationActivity(_) | Projection::Standby(_),
            Feature::Dictation
        ) | (
            Projection::Providers(_) | Projection::LocalModels(_),
            Feature::Providers
        ) | (
            Projection::History(_)
                | Projection::UnsavedDictations(_)
                | Projection::RecordMaterials { .. }
                | Projection::Report(_)
                | Projection::Records(_)
                | Projection::Activity(_)
                | Projection::Usage(_),
            Feature::History
        ) | (
            Projection::StyleRuntime(_),
            Feature::Knowledge | Feature::Lifecycle
        ) | (
            Projection::Knowledge(_) | Projection::Expression(_),
            Feature::Knowledge
        ) | (Projection::Assist(_), Feature::Assist)
            | (Projection::Remote(_), Feature::Remote)
            | (
                Projection::Sync(_) | Projection::SyncDetails(_),
                Feature::Sync
            )
            | (Projection::Marketplace(_), Feature::Marketplace)
    )
}
