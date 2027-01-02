use crate::model::*;
use openless_credentials_contract::{CredentialRef, ProtectedInput};
use openless_values::{BoxFuture, BoxStream};

pub trait RemoteTransport: Send + Sync {
    /// Generate six uniformly random decimal digits for the private, local pairing display.
    fn pairing_pin(&self) -> Result<ProtectedInput, RemoteError>;
    fn configure(&self, config: RemoteConfig) -> BoxFuture<'_, Result<(), RemoteError>>;
    fn status(&self) -> BoxFuture<'_, Result<RemoteService, RemoteError>>;
    fn revoke(&self, peer: openless_values::DeviceId) -> BoxFuture<'_, Result<(), RemoteError>>;
    fn incoming(&self) -> BoxStream<'static, Result<RemoteInput, RemoteError>>;
    fn send(&self, reply: RemoteReply) -> BoxFuture<'_, Result<(), RemoteError>>;
}

pub trait PairingAuthenticator: Send + Sync {
    /// Compare against the protected reference in constant time without exposing the PIN.
    fn verify(
        &self,
        expected: CredentialRef,
        candidate: ProtectedInput,
    ) -> BoxFuture<'_, Result<PairingDecision, RemoteError>>;
}
