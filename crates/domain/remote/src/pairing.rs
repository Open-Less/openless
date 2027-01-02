use std::collections::HashMap;

use openless_credentials_contract::{CredentialRef, CredentialVault, ProtectedInput};
use openless_remote_contract::{
    PairingAttempt, PairingAuthenticator, PairingDecision, RemoteError,
};
use openless_values::{BoxFuture, DeviceId, MonotonicTick};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

pub struct PinVerifier<V>(pub V);

pub(crate) fn valid(pin: &[u8]) -> bool {
    pin.len() == 6 && pin.iter().all(u8::is_ascii_digit)
}

impl<V> PairingAuthenticator for PinVerifier<V>
where
    V: std::ops::Deref + Send + Sync,
    V::Target: CredentialVault,
{
    fn verify(
        &self,
        expected: CredentialRef,
        candidate: ProtectedInput,
    ) -> BoxFuture<'_, Result<PairingDecision, RemoteError>> {
        let candidate = Zeroizing::new(candidate.0);
        Box::pin(async move {
            let secret = Zeroizing::new(
                self.0
                    .resolve(expected)
                    .await
                    .map_err(|_| RemoteError::AuthenticationUnavailable)?
                    .0,
            );
            // Only the public input is syntax checked. Never branch on secret digits.
            let expected: &[u8; 6] = secret
                .as_ref()
                .try_into()
                .map_err(|_| RemoteError::AuthenticationUnavailable)?;
            let supplied: &[u8; 6] = candidate.as_ref().try_into().unwrap_or(&[0; 6]);
            let matches = expected.ct_eq(supplied);
            Ok(if bool::from(matches) & valid(&candidate) {
                PairingDecision::Accepted
            } else {
                PairingDecision::Rejected
            })
        })
    }
}

const MINUTE: u64 = 60_000_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Origin {
    Address(std::net::IpAddr),
    Device(DeviceId),
}

impl From<&PairingAttempt> for Origin {
    fn from(attempt: &PairingAttempt) -> Self {
        attempt
            .origin
            .map_or(Self::Device(attempt.peer), Self::Address)
    }
}

#[derive(Default)]
pub(crate) struct Attempts {
    peers: HashMap<Origin, (u8, MonotonicTick)>,
    recent: Vec<MonotonicTick>,
    total: u8,
}

impl Attempts {
    pub fn check(&mut self, peer: Origin, now: MonotonicTick) -> Result<(), RemoteError> {
        if let Some(&(count, last)) = self.peers.get(&peer)
            && count >= 5
        {
            if now.0.saturating_sub(last.0) < MINUTE {
                return Err(RemoteError::RateLimited);
            }
            self.peers.remove(&peer);
        }
        Ok(())
    }

    /// Retire the code on a distributed burst or a sustained series of failures.
    pub fn reject(&mut self, peer: Origin, now: MonotonicTick) -> bool {
        let entry = self.peers.entry(peer).or_insert((0, now));
        entry.0 += 1;
        entry.1 = now;
        self.total += 1;
        self.recent.retain(|at| now.0.saturating_sub(at.0) < MINUTE);
        self.recent.push(now);
        self.recent.len() >= 20 || self.total >= 100
    }
}
