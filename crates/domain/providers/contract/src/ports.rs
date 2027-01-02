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
///         advanced: Default::default(),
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
    fn hotword_trace(&self, _action: TraceControl) -> Result<Option<HotwordTrace>, ProviderError> {
        Err(ProviderError::Unsupported)
    }
    fn encode_secret(
        &self,
        secret: ProviderSecret,
    ) -> Result<openless_credentials_contract::ProtectedInput, ProviderError> {
        match secret {
            ProviderSecret::ApiKey(input) => Ok(input),
            _ => Err(ProviderError::Unsupported),
        }
    }
    fn seal_account(
        &self,
        _reference: openless_credentials_contract::CredentialRef,
    ) -> BoxFuture<'_, Result<(), ProviderError>> {
        Box::pin(async { Err(ProviderError::Unsupported) })
    }
    /// Browser authorization is per channel. Finish owns the pending loopback listener.
    /// Every successful Finish stages a distinct grant until seal or discard.
    /// Begin and failed attempts preserve these grants. Inspect sees only saved grants.
    fn account(
        &self,
        _channel: openless_values::ChannelId,
        _action: AccountAction,
    ) -> BoxFuture<'_, Result<AccountResult, ProviderError>> {
        Box::pin(async { Err(ProviderError::Unsupported) })
    }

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

    fn inspect(
        &self,
        _model: LocalModelId,
    ) -> BoxFuture<'_, Result<LocalModelDetails, LocalModelError>> {
        Box::pin(async { Err(LocalModelError::RuntimeUnavailable) })
    }
    /// Verify the requested installed generation against the built-in test utterance.
    fn test(
        &self,
        _model: InstalledModel,
    ) -> BoxFuture<'_, Result<LocalModelTest, LocalModelError>> {
        Box::pin(async { Err(LocalModelError::RuntimeUnavailable) })
    }

    /// Install publishes only verified models. A failed relocation leaves the previous
    /// location usable. Completion means the new catalog state has been persisted.
    fn change(
        &self,
        change: LocalModelChange,
    ) -> BoxStream<'static, Result<LocalModelEvent, LocalModelError>>;
}

pub const WAKE_MODEL_ID: &str = "zipformer-bilingual-zh-en-streaming";

/// Verified local inference only. Discard the detector on any loss of authority.
/// Each push returns a completed utterance, or None while collecting speech.
pub trait WakeDetector: Send {
    fn accept(
        &mut self,
        pcm: openless_values::NormalizedPcm,
    ) -> BoxFuture<'_, Result<Option<String>, LocalModelError>>;
}

pub trait LocalAsrRuntime: Send + Sync {
    fn acquire_wake(&self) -> BoxFuture<'_, Result<Box<dyn WakeDetector>, LocalModelError>> {
        Box::pin(async { Err(LocalModelError::RuntimeUnavailable) })
    }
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
