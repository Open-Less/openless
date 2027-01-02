//! The domain authenticates the peer and orders its frames. The application
//! owns the stream and maps the transport session to the live speech owner.
use crate::{Core, Job, ResultOf, dictation::Input, facade::*, next, operations::Inbox};
use OperationError::Remote as Fault;
use openless_domain_remote::Remote;
use openless_remote_contract::*;
use std::{future::pending, sync::Arc};

fn streaming(state: &RemoteState) -> Option<RemoteSession> {
    match state {
        RemoteState::Streaming { source, .. } => Some(*source),
        _ => None,
    }
}
impl Core {
    pub async fn generate_pin(&self, job: &Job) -> crate::Outcome {
        let available = self.events.read(|s| {
            s.saved
                .as_ref()
                .is_some_and(|p| p.settings.desktop.remote.enabled)
                && matches!(s.remote, RemoteState::Offline | RemoteState::Pairing { .. })
        });
        if !available {
            return Err(OperationError::InvalidInput);
        }
        let transport = &self.ports.assistance.remote;
        if !job.wait(transport.status()).await?.map_err(Fault)?.running {
            return Err(Fault(RemoteError::TransportUnavailable));
        }
        let pin = transport.pairing_pin().map_err(Fault)?;
        let generation = Generation(job.id.0);
        let private = credentials::ProtectedValue(pin.0.clone());
        let expires_at = MonotonicTick(
            self.ports
                .lifecycle
                .clock
                .monotonic()
                .0
                .saturating_add(300_000_000_000),
        );
        self.remote
            .send(
                job,
                RemoteCommand::EnablePairing {
                    pin,
                    expires_at,
                    generation,
                },
            )
            .await?;
        Ok(OperationOutput::RemotePin(private, generation))
    }
    pub async fn remote_loop(self: Arc<Self>, mut commands: Inbox<RemoteCommand>) {
        let p = &self.ports.assistance;
        let mut permissions = self.preferences.subscribe();
        let mut lost = self.capture_lost.subscribe();
        let mut ready = permissions.borrow_and_update().is_some();
        let mut remote = Remote::new(&*self.ports.storage.credentials, &*p.pairing);
        if let Some(config) = self
            .events
            .read(|s| s.saved.as_ref().map(|p| p.settings.desktop.remote.clone()))
        {
            let _ = remote
                .command(
                    RemoteCommand::Configure(config.clone()),
                    self.ports.lifecycle.clock.monotonic(),
                )
                .await;
            if config.enabled
                && self.preferences.borrow().is_some()
                && let Err(e) = p.remote.configure(config).await
            {
                self.startup_error(Fault(e))
            }
        }
        let mut incoming = None;
        let mut shutdown = self.shutdown.subscribe();
        let clock = &self.ports.lifecycle.clock;
        loop {
            let before = remote.state();
            if ready && matches!(before, RemoteState::Offline) {
                // A trusted browser can return without opening another PIN window.
                let remembered = p
                    .remote
                    .status()
                    .await
                    .is_ok_and(|s| s.running && !s.devices.is_empty());
                if remembered && incoming.is_none() {
                    incoming = Some(p.remote.incoming());
                } else if !remembered {
                    incoming = None;
                }
            }
            let timeout = match before {
                RemoteState::Pairing { expires_at, .. } => clock.sleep_until(expires_at),
                _ => Box::pin(pending()) as BoxFuture<'_, ()>,
            };
            let packet = async {
                match &mut incoming {
                    Some(stream) => next(stream).await,
                    None => pending().await,
                }
            };
            let mut reply = None;
            let result = tokio::select! {
                biased;
                () = async { let _ = shutdown.wait_for(|halt| *halt).await; } => {
                    let _ = remote.command(RemoteCommand::DisablePairing, clock.monotonic()).await;
                    if ready && self.events.read(|s| s.saved.as_ref().is_some_and(|p| p.settings.desktop.remote.enabled)) {
                        let _ = p.remote.configure(RemoteConfig::default()).await;
                    }
                    break;
                }
                _ = lost.changed() => {
                    ready = false;
                    incoming = None;
                    let stop = RemoteCommand::Configure(RemoteConfig::default());
                    let local = remote.command(stop, clock.monotonic()).await;
                    let stopped = p.remote.configure(RemoteConfig::default()).await;
                    self.changed(Feature::Remote);
                    local.and(stopped).map_err(Fault)
                }
                _ = permissions.changed() => {
                    let current = permissions.borrow_and_update().clone();
                    let resume = !ready;
                    ready = current.is_some();
                    if let Some(prefs) = current && resume && prefs.desktop.remote.enabled {
                        let config = prefs.desktop.remote;
                        let local = remote.command(RemoteCommand::Configure(config.clone()), clock.monotonic()).await;
                        let result = p.remote.configure(config).await;
                        self.changed(Feature::Remote);
                        local.and(result).map_err(Fault)
                    } else {
                        Ok(())
                    }
                }
                _ = timeout => remote.expire(clock.monotonic()).await.map_err(Fault),
                request = commands.recv() => {
                    let Some(request) = request else { break };
                    reply = Some(request.result);
                    self.remote_command(&mut remote, &request.job, request.input).await
                }
                event = packet, if ready => match event {
                    Some(Ok(packet)) => self.remote_packet(&mut remote, packet).await,
                    event => {
                        let error = event.and_then(Result::err).unwrap_or(RemoteError::TransportUnavailable);
                        let close = match before {
                            RemoteState::Streaming { source, .. } => RemoteCommand::Disconnect(source.peer),
                            RemoteState::Paired(id) => RemoteCommand::Disconnect(id),
                            _ => RemoteCommand::DisablePairing,
                        };
                        let _ = remote.command(close, clock.monotonic()).await;
                        Err(Fault(error))
                    }
                }
            };
            let state = remote.state();
            if matches!(state, RemoteState::Pairing { .. }) && incoming.is_none() {
                incoming = Some(p.remote.incoming());
            }
            if let Some(source) = streaming(&before)
                && matches!(state, RemoteState::Offline)
            {
                let _ = self
                    .speech
                    .send(&Job::new(self.id()), Input::RemoteAbort(source))
                    .await;
            }
            if before != state {
                self.events.change(Feature::Remote, |s| s.remote = state)
            }
            if let Some(tx) = reply {
                let _ = tx.send(result);
            } else if let Err(error) = result {
                self.events.emit(EventPayload::OperationFailed {
                    operation: self.id(),
                    error,
                });
            }
        }
    }
    async fn remote_command(
        &self,
        remote: &mut Remote<'_>,
        job: &Job,
        command: RemoteCommand,
    ) -> ResultOf {
        job.commit()?;
        let previous = self
            .events
            .read(|s| s.saved.as_ref().map(|p| p.settings.desktop.remote.clone()))
            .ok_or(OperationError::Unavailable)?;
        let transport = &self.ports.assistance.remote;
        if self.preferences.borrow().is_none()
            && matches!(
                &command,
                RemoteCommand::BeginPairing(_)
                    | RemoteCommand::EnablePairing { .. }
                    | RemoteCommand::Restart
                    | RemoteCommand::Configure(RemoteConfig { enabled: true, .. })
            )
        {
            return Err(Fault(RemoteError::TransportUnavailable));
        }
        let command = match command {
            RemoteCommand::Configure(mut config) => {
                if config.port == 0 {
                    return Err(OperationError::InvalidInput);
                }
                config.revoked.extend(&previous.revoked);
                config.revoked.sort_unstable();
                config.revoked.dedup();
                transport.configure(config.clone()).await.map_err(Fault)?;
                if let Err(error) = self
                    .capture_settings(job, |p| p.desktop.remote = config.clone())
                    .await
                {
                    transport.configure(previous).await.map_err(Fault)?;
                    return Err(error);
                }
                // Reconfiguring replaces the listener and closes every previous socket.
                if let RemoteState::Paired(peer)
                | RemoteState::Streaming {
                    source: RemoteSession { peer, .. },
                    ..
                } = remote.state()
                {
                    remote
                        .command(
                            RemoteCommand::Disconnect(peer),
                            self.ports.lifecycle.clock.monotonic(),
                        )
                        .await
                        .map_err(Fault)?;
                }
                self.changed(Feature::Remote);
                RemoteCommand::Configure(config)
            }
            RemoteCommand::Restart => {
                transport.configure(previous).await.map_err(Fault)?;
                self.changed(Feature::Remote);
                RemoteCommand::Restart
            }
            RemoteCommand::ForgetAll => {
                let mut peers = transport
                    .status()
                    .await
                    .map_err(Fault)?
                    .devices
                    .into_iter()
                    .map(|d| d.id)
                    .collect::<std::collections::BTreeSet<_>>();
                match remote.state() {
                    RemoteState::Streaming { source, .. } => {
                        peers.insert(source.peer);
                    }
                    RemoteState::Paired(id) => {
                        peers.insert(id);
                    }
                    _ => {}
                }
                self.capture_settings(job, |p| {
                    for id in &peers {
                        if !p.desktop.remote.revoked.contains(id) {
                            p.desktop.remote.revoked.push(*id)
                        }
                    }
                })
                .await?;
                let mut failure = None;
                for id in peers {
                    let reply = remote
                        .command(
                            RemoteCommand::Revoke(id),
                            self.ports.lifecycle.clock.monotonic(),
                        )
                        .await
                        .map_err(Fault)?;
                    if let Err(e) = transport.revoke(id).await {
                        failure = Some(e)
                    }
                    if let Some(reply) = reply
                        && let Err(e) = transport.send(reply).await
                    {
                        failure = Some(e)
                    }
                }
                remote
                    .command(
                        RemoteCommand::ForgetAll,
                        self.ports.lifecycle.clock.monotonic(),
                    )
                    .await
                    .map_err(Fault)?;
                self.changed(Feature::Remote);
                return failure.map_or(Ok(()), |e| Err(Fault(e)));
            }
            RemoteCommand::Revoke(peer) => {
                self.capture_settings(job, |p| {
                    if !p.desktop.remote.revoked.contains(&peer) {
                        p.desktop.remote.revoked.push(peer)
                    }
                })
                .await?;
                let reply = remote
                    .command(
                        RemoteCommand::Revoke(peer),
                        self.ports.lifecycle.clock.monotonic(),
                    )
                    .await
                    .map_err(Fault)?;
                self.changed(Feature::Remote);
                transport.revoke(peer).await.map_err(Fault)?;
                if let Some(reply) = reply {
                    transport.send(reply).await.map_err(Fault)?
                }
                return Ok(());
            }
            other => other,
        };
        if let Some(reply) = remote
            .command(command, self.ports.lifecycle.clock.monotonic())
            .await
            .map_err(Fault)?
        {
            self.ports
                .assistance
                .remote
                .send(reply)
                .await
                .map_err(Fault)?;
        }
        Ok(())
    }
    async fn remote_packet(&self, remote: &mut Remote<'_>, packet: RemoteInput) -> ResultOf {
        let clock = &self.ports.lifecycle.clock;
        let before = remote.state();
        let start = matches!(packet, RemoteInput::Start(_));
        let end = matches!(packet, RemoteInput::End { .. });
        let cancel = matches!(packet, RemoteInput::Cancel(_));
        let operation = match &packet {
            RemoteInput::Pair(attempt) => Some(attempt.operation),
            RemoteInput::Resume { operation, .. } => Some(*operation),
            _ => None,
        };
        let (reply, frame) = match remote.receive(packet, || clock.monotonic()).await {
            Ok(result) => result,
            Err(error) => {
                if let Some(operation) = operation {
                    let decision = match error {
                        RemoteError::RateLimited => PairingDecision::Locked,
                        _ => PairingDecision::Rejected,
                    };
                    self.ports
                        .assistance
                        .remote
                        .send(RemoteReply::Pairing {
                            operation,
                            decision,
                        })
                        .await
                        .map_err(Fault)?;
                    if matches!(
                        error,
                        RemoteError::RateLimited | RemoteError::SessionExpired
                    ) {
                        return Ok(());
                    }
                }
                return Err(Fault(error));
            }
        };
        let job = Job::new(self.id());
        let input = if start {
            Some(Input::RemoteStart(
                streaming(&remote.state()).ok_or(Fault(RemoteError::SessionExpired))?,
            ))
        } else if cancel {
            streaming(&before).map(Input::RemoteAbort)
        } else if end {
            streaming(&before).map(Input::RemoteEnd)
        } else {
            streaming(&before)
                .zip(frame)
                .map(|(s, frame)| Input::RemoteAudio(s, frame))
        };
        if let Some(input) = input
            && let Err(error) = self.speech.send(&job, input).await
        {
            if let Some(source) = streaming(&remote.state()) {
                let _ = self
                    .remote_command(remote, &job, RemoteCommand::Disconnect(source.peer))
                    .await;
            }
            return Err(error);
        }
        if let Some(reply) = reply {
            self.ports
                .assistance
                .remote
                .send(reply)
                .await
                .map_err(Fault)?;
        }
        Ok(())
    }
}
