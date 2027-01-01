use openless_values::{BoxFuture, BoxStream, PageRequest};

use crate::model::*;

pub trait ChannelStore: Send + Sync {
    fn load(&self) -> BoxFuture<'_, Result<ProviderConfiguration, ChannelStoreError>>;

    /// Atomically replace the configuration if its revision is current.
    fn save(
        &self,
        desired: ProviderConfiguration,
    ) -> BoxFuture<'_, Result<ProviderConfiguration, ChannelStoreError>>;
}

/// Uses the supplied cloud configuration for each call.
///
/// ```
/// use openless_providers_contract::{
///     CloudChannel, ProviderConnection, ProviderError, ProviderEvent, ProviderModel,
///     ProviderRequest, ProviderRole, ProviderTransport, ServiceId,
/// };
/// use openless_values::{BoxFuture, BoxStream};
/// use std::future::{Future, ready};
/// use std::task::{Context, Poll, Waker};
///
/// struct Offline;
///
/// impl ProviderTransport for Offline {
///     fn probe(&self, _: ProviderConnection) -> BoxFuture<'_, Result<(), ProviderError>> {
///         Box::pin(ready(Err(ProviderError::Offline)))
///     }
///
///     fn list_models(
///         &self,
///         _: ProviderConnection,
///     ) -> BoxFuture<'_, Result<Vec<ProviderModel>, ProviderError>> {
///         Box::pin(ready(Err(ProviderError::Offline)))
///     }
///
///     fn start(
///         &self,
///         _: ProviderRequest,
///     ) -> BoxFuture<'_, Result<BoxStream<'static, Result<ProviderEvent, ProviderError>>, ProviderError>>
///     {
///         Box::pin(ready(Err(ProviderError::Offline)))
///     }
/// }
///
/// let transport: &dyn ProviderTransport = &Offline;
/// let mut probe = transport.probe(ProviderConnection {
///     role: ProviderRole::Asr,
///     channel: CloudChannel {
///         service: ServiceId("example".into()),
///         endpoint: None,
///         model: None,
///         credential: None,
///     },
/// });
/// let mut context = Context::from_waker(Waker::noop());
/// assert_eq!(Future::poll(probe.as_mut(), &mut context), Poll::Ready(Err(ProviderError::Offline)));
/// ```
pub trait ProviderTransport: Send + Sync {
    fn probe(&self, connection: ProviderConnection) -> BoxFuture<'_, Result<(), ProviderError>>;

    fn list_models(
        &self,
        connection: ProviderConnection,
    ) -> BoxFuture<'_, Result<Vec<ProviderModel>, ProviderError>>;

    /// The stream terminates after an error. Dropping it cancels remaining work.
    fn start(
        &self,
        request: ProviderRequest,
    ) -> BoxFuture<
        '_,
        Result<BoxStream<'static, Result<ProviderEvent, ProviderError>>, ProviderError>,
    >;
}

pub trait LocalModelCatalog: Send + Sync {
    fn browse(
        &self,
        page: PageRequest,
    ) -> BoxFuture<'_, Result<LocalModelCatalogPage, LocalModelError>>;

    /// Install publishes only verified models. A failed relocation leaves the previous
    /// location usable. Completion means the new catalog state has been persisted.
    fn change(
        &self,
        change: LocalModelChange,
    ) -> BoxStream<'static, Result<LocalModelEvent, LocalModelError>>;
}

pub trait LocalAsrRuntime: Send + Sync {
    /// Pins the identified installation generation for the lifetime of the lease.
    fn acquire(
        &self,
        model: InstalledModel,
    ) -> BoxFuture<'_, Result<Box<dyn RuntimeLease>, LocalModelError>>;
}

pub trait RuntimeLease: Send + Sync {
    /// The lease remains in use until both this handle and its in-flight streams are dropped.
    fn recognize(
        &self,
        request: RecognitionRequest,
    ) -> BoxStream<'static, Result<TextUpdate, ProviderError>>;
}
