//! Single-peer remote input. The application owns the transport, clock and dictation sink.
mod codec;
mod pairing;

pub use codec::FrameCodec;
use openless_credentials_contract::{
    CredentialRef, CredentialVault, ProtectedInput, SecretPurpose,
};
use openless_remote_contract::*;
use openless_values::{AudioFrame, MonotonicTick, SequenceNo, SessionId};
pub use pairing::PinVerifier;
use std::collections::HashSet;
use zeroize::Zeroizing;

pub struct Remote<'a> {
    vault: &'a dyn CredentialVault,
    authenticator: &'a dyn PairingAuthenticator,
    state: RemoteState,
    code: Option<CredentialRef>,
    enabled: bool,
    attempts: pairing::Attempts,
    sessions: HashSet<SessionId>,
    revoked: HashSet<openless_values::DeviceId>,
}

impl<'a> Remote<'a> {
    pub fn new(
        vault: &'a dyn CredentialVault,
        authenticator: &'a dyn PairingAuthenticator,
    ) -> Self {
        Self {
            vault,
            authenticator,
            state: RemoteState::Offline,
            code: None,
            enabled: false,
            attempts: pairing::Attempts::default(),
            sessions: HashSet::new(),
            revoked: HashSet::new(),
        }
    }

    pub fn state(&self) -> RemoteState {
        self.state.clone()
    }

    /// Call at the advertised deadline even when the transport is idle.
    pub async fn expire(&mut self, now: MonotonicTick) -> Result<(), RemoteError> {
        if let RemoteState::Pairing { expires_at, .. } = self.state
            && now >= expires_at
        {
            self.retire().await?;
        }
        Ok(())
    }

    async fn retire(&mut self) -> Result<(), RemoteError> {
        self.state = RemoteState::Offline;
        if let Some(key) = self.code.clone() {
            self.vault
                .remove(key)
                .await
                .map_err(|_| RemoteError::AuthenticationUnavailable)?;
            self.code = None;
        }
        Ok(())
    }

    pub async fn command(
        &mut self,
        command: RemoteCommand,
        now: MonotonicTick,
    ) -> Result<Option<RemoteReply>, RemoteError> {
        match command {
            RemoteCommand::ForgetAll => {
                self.retire().await?;
                self.sessions.clear();
            }
            RemoteCommand::Configure(config) => {
                self.enabled = config.enabled;
                self.revoked.extend(config.revoked);
                if !config.enabled {
                    self.retire().await?;
                    self.sessions.clear();
                } else if let RemoteState::Paired(peer)
                | RemoteState::Streaming {
                    source: RemoteSession { peer, .. },
                    ..
                } = self.state
                    && self.revoked.contains(&peer)
                {
                    self.disconnect(peer)?;
                    return Ok(Some(RemoteReply::Disconnect(peer)));
                }
            }
            RemoteCommand::Restart => {
                self.retire().await?;
                self.sessions.clear();
            }
            RemoteCommand::Revoke(peer) => {
                self.revoked.insert(peer);
                if self.disconnect(peer).is_ok() {
                    return Ok(Some(RemoteReply::Disconnect(peer)));
                }
            }
            RemoteCommand::BeginPairing(_) | RemoteCommand::EnablePairing { .. } => {
                let (pin, expires_at, generation) = match command {
                    RemoteCommand::BeginPairing(pin) => (
                        pin,
                        MonotonicTick(now.0.saturating_add(120_000_000_000)),
                        openless_values::Generation(now.0),
                    ),
                    RemoteCommand::EnablePairing {
                        pin,
                        expires_at,
                        generation,
                    } => (pin, expires_at, generation),
                    _ => unreachable!(),
                };
                let mut pin = Zeroizing::new(pin.0);
                if !matches!(
                    self.state,
                    RemoteState::Offline | RemoteState::Pairing { .. }
                ) || !pairing::valid(&pin)
                    || expires_at <= now
                {
                    return Err(RemoteError::AuthenticationUnavailable);
                }
                let rotating = matches!(self.state, RemoteState::Pairing { .. });
                self.retire().await?;
                let code = self
                    .vault
                    .store(
                        SecretPurpose::RemotePairing,
                        ProtectedInput(std::mem::take(&mut *pin)),
                    )
                    .await
                    .map_err(|_| RemoteError::AuthenticationUnavailable)?;
                if !rotating {
                    self.attempts = pairing::Attempts::default();
                }
                self.code = Some(code);
                self.state = RemoteState::Pairing {
                    expires_at,
                    generation,
                };
            }
            RemoteCommand::DisablePairing => {
                if self.code.is_some() {
                    self.retire().await?;
                }
            }
            RemoteCommand::Disconnect(peer) => {
                self.disconnect(peer)?;
                return Ok(Some(RemoteReply::Disconnect(peer)));
            }
        }
        Ok(None)
    }

    fn disconnect(&mut self, peer: openless_values::DeviceId) -> Result<(), RemoteError> {
        match self.state {
            RemoteState::Paired(id)
            | RemoteState::Streaming {
                source: RemoteSession { peer: id, .. },
                ..
            } if id == peer => {
                self.state = RemoteState::Offline;
                self.sessions.clear();
                Ok(())
            }
            _ => Err(RemoteError::SessionExpired),
        }
    }

    async fn pair(
        &mut self,
        request: PairingAttempt,
        clock: impl Fn() -> MonotonicTick,
    ) -> Result<RemoteReply, RemoteError> {
        let origin = pairing::Origin::from(&request);
        let mut pin = Zeroizing::new(request.pin.0);
        if self.revoked.contains(&request.peer) {
            return Ok(RemoteReply::Pairing {
                operation: request.operation,
                decision: PairingDecision::Rejected,
            });
        }
        let now = clock();
        let RemoteState::Pairing { expires_at, .. } = self.state else {
            return Err(RemoteError::SessionExpired);
        };
        if now >= expires_at {
            self.retire().await?;
            return Err(RemoteError::SessionExpired);
        }
        self.attempts.check(origin, now)?;
        let key = self
            .code
            .clone()
            .ok_or(RemoteError::AuthenticationUnavailable)?;
        let decision = self
            .authenticator
            .verify(key, ProtectedInput(std::mem::take(&mut *pin)))
            .await?;
        let finished = clock();
        if finished >= expires_at || finished < now {
            self.retire().await?;
            return Err(RemoteError::SessionExpired);
        }
        match decision {
            PairingDecision::Accepted => {
                self.retire().await?;
                self.state = RemoteState::Paired(request.peer);
            }
            PairingDecision::Rejected if self.attempts.reject(origin, finished) => {
                self.retire().await?
            }
            _ => {}
        }
        Ok(RemoteReply::Pairing {
            operation: request.operation,
            decision,
        })
    }

    /// A returned frame is ready to forward exactly once. Acknowledgements carry
    /// the next sequence expected, including for empty streams.
    pub async fn receive(
        &mut self,
        input: RemoteInput,
        clock: impl Fn() -> MonotonicTick,
    ) -> Result<(Option<RemoteReply>, Option<AudioFrame>), RemoteError> {
        let (source, next_sequence, frame) = match input {
            RemoteInput::Pair(attempt) => {
                return Ok((Some(self.pair(attempt, clock).await?), None));
            }
            RemoteInput::Resume { operation, peer } => {
                let decision = if self.enabled
                    && !self.revoked.contains(&peer)
                    && matches!(
                        self.state,
                        RemoteState::Offline | RemoteState::Pairing { .. }
                    ) {
                    self.retire().await?;
                    self.state = RemoteState::Paired(peer);
                    PairingDecision::Accepted
                } else {
                    PairingDecision::Rejected
                };
                return Ok((
                    Some(RemoteReply::Pairing {
                        operation,
                        decision,
                    }),
                    None,
                ));
            }
            RemoteInput::Cancel(source) => {
                if !matches!(self.state, RemoteState::Streaming { source: active, .. } if source == active)
                {
                    return Err(RemoteError::SessionExpired);
                }
                self.state = RemoteState::Paired(source.peer);
                return Ok((None, None));
            }
            RemoteInput::Disconnected(peer) => {
                self.disconnect(peer)?;
                return Ok((None, None));
            }
            RemoteInput::Start(source) => {
                if self.state != RemoteState::Paired(source.peer)
                    || !self.sessions.insert(source.session)
                {
                    return Err(RemoteError::SessionExpired);
                }
                (source, SequenceNo(0), None)
            }
            RemoteInput::Audio { source, frame } => {
                self.check_sequence(source, frame.sequence)?;
                codec::validate(&frame)?;
                let next = frame
                    .sequence
                    .0
                    .checked_add(1)
                    .ok_or(RemoteError::InvalidFrame)?;
                (source, SequenceNo(next), Some(frame))
            }
            RemoteInput::End {
                source,
                next_sequence,
            } => {
                self.check_sequence(source, next_sequence)?;
                self.state = RemoteState::Paired(source.peer);
                return Ok((
                    Some(RemoteReply::Acknowledge {
                        source,
                        next_sequence,
                    }),
                    None,
                ));
            }
        };
        self.state = RemoteState::Streaming {
            source,
            next_sequence,
        };
        Ok((
            Some(RemoteReply::Acknowledge {
                source,
                next_sequence,
            }),
            frame,
        ))
    }

    fn check_sequence(
        &self,
        source: RemoteSession,
        sequence: SequenceNo,
    ) -> Result<(), RemoteError> {
        match self.state {
            RemoteState::Streaming {
                source: active,
                next_sequence,
            } if active == source => {
                if sequence == next_sequence {
                    Ok(())
                } else {
                    Err(RemoteError::InvalidFrame)
                }
            }
            _ => Err(RemoteError::SessionExpired),
        }
    }
}
