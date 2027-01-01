use crate::model::*;
use openless_credentials_contract::{CredentialRef, ProtectedInput};
use openless_values::{BoxFuture, BoxStream};

pub trait RemoteTransport: Send + Sync {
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
