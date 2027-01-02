use openless_credentials_contract::*;
use openless_domain_remote::*;
use openless_remote_contract::*;
use openless_values::*;
use std::{
    future::Future,
    sync::Mutex,
    task::{Context, Poll, Waker},
};

fn run<T>(f: impl Future<Output = T>) -> T {
    match std::pin::pin!(f)
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("synthetic ports complete synchronously"),
    }
}

#[derive(Default)]
struct Vault(Mutex<Option<Box<[u8]>>>);

impl CredentialVault for Vault {
    fn store(
        &self,
        purpose: SecretPurpose,
        input: ProtectedInput,
    ) -> VaultResult<'_, CredentialRef> {
        Box::pin(async move {
            assert_eq!(purpose, SecretPurpose::RemotePairing);
            *self.0.lock().unwrap() = Some(input.0);
            Ok(CredentialRef("pair".into()))
        })
    }
    fn resolve(&self, reference: CredentialRef) -> VaultResult<'_, ProtectedValue> {
        Box::pin(async move {
            assert_eq!(reference.0, "pair");
            self.0
                .lock()
                .unwrap()
                .clone()
                .map(ProtectedValue)
                .ok_or(CredentialError::Missing)
        })
    }
    fn remove(&self, _: CredentialRef) -> VaultResult<'_, ()> {
        Box::pin(async move {
            self.0.lock().unwrap().take();
            Ok(())
        })
    }
}

const PHONE: DeviceId = DeviceId(8);
const SOURCE: RemoteSession = RemoteSession {
    peer: PHONE,
    session: SessionId(70),
};
const TOKEN: [u8; 16] = *b"0123456789abcdef";

fn pin(s: &str) -> ProtectedInput {
    ProtectedInput(s.as_bytes().into())
}
fn enable(pin_text: &str) -> RemoteCommand {
    RemoteCommand::EnablePairing {
        generation: openless_values::Generation(1),
        pin: pin(pin_text),
        expires_at: MonotonicTick(120_000_000_000),
    }
}
fn pair(peer: DeviceId, value: &str) -> RemoteInput {
    RemoteInput::Pair(PairingAttempt {
        origin: None,
        operation: OperationId(11),
        peer,
        pin: pin(value),
    })
}

#[test]
fn verifier_checks_fixed_width_digits_including_leading_zeros_and_fails_closed() {
    let vault = Vault::default();
    let verifier = PinVerifier(&vault);
    let key = run(vault.store(SecretPurpose::RemotePairing, pin("024680"))).unwrap();
    for incorrect in ["924680", "024681", "24680", "0246800", "02468x", ""] {
        assert_eq!(
            run(verifier.verify(key.clone(), pin(incorrect))),
            Ok(PairingDecision::Rejected)
        );
    }
    assert_eq!(
        run(verifier.verify(key.clone(), pin("024680"))),
        Ok(PairingDecision::Accepted)
    );
    run(vault.remove(key.clone())).unwrap();
    assert_eq!(
        run(verifier.verify(key, pin("024680"))),
        Err(RemoteError::AuthenticationUnavailable)
    );
}

#[test]
fn pairing_expires_limits_retries_and_removes_the_code() {
    let vault = Vault::default();
    let verifier = PinVerifier(&vault);
    let mut remote = Remote::new(&vault, &verifier);
    let now = || MonotonicTick(1);
    for invalid in ["12345", "11111a", "1234567"] {
        assert!(run(remote.command(enable(invalid), now())).is_err());
    }
    assert!(vault.0.lock().unwrap().is_none());
    run(remote.command(enable("000007"), now())).unwrap();
    for _ in 0..5 {
        assert!(matches!(
            run(remote.receive(pair(PHONE, "010007"), now)),
            Ok((
                Some(RemoteReply::Pairing {
                    operation: OperationId(11),
                    decision: PairingDecision::Rejected
                }),
                None
            ))
        ));
    }
    assert!(matches!(
        run(remote.receive(pair(PHONE, "000007"), now)),
        Err(RemoteError::RateLimited)
    ));
    assert!(matches!(
        run(remote.receive(pair(PHONE, "000007"), || MonotonicTick(120_000_000_000))),
        Err(RemoteError::SessionExpired)
    ));
    assert_eq!(remote.state(), RemoteState::Offline);
    assert!(vault.0.lock().unwrap().is_none());
    run(remote.command(enable("000008"), MonotonicTick(3))).unwrap();
    for i in 0..20 {
        run(remote.receive(pair(DeviceId(i), "999998"), || MonotonicTick(4))).unwrap();
    }
    assert!(matches!(
        run(remote.receive(pair(PHONE, "000008"), || MonotonicTick(5))),
        Err(RemoteError::RateLimited | RemoteError::SessionExpired)
    ));
    assert!(vault.0.lock().unwrap().is_none());
}

#[test]
fn ol20_wire_format_preserves_uuid_sequence_and_signed_little_endian_samples() {
    let codec = FrameCodec::new(SOURCE, TOKEN);
    let pcm = NormalizedPcm(vec![i16::MIN, 1, i16::MAX]);
    let seq = SequenceNo(0x0102030405060708);
    let encoded = codec.encode(seq, &pcm).unwrap();
    assert_eq!(
        encoded,
        b"OL200123456789abcdef\x01\x02\x03\x04\x05\x06\x07\x08\x00\x80\x01\x00\xff\x7f"
    );
    let RemoteInput::Audio { source, frame } = codec.decode(&encoded, MonotonicTick(321)).unwrap()
    else {
        panic!()
    };
    assert_eq!(source, SOURCE);
    assert_eq!(frame.sequence, seq);
    assert_eq!(frame.timestamp, MonotonicTick(321));
    assert_eq!(frame.samples, [-1.0, 1.0 / 32768.0, 32767.0 / 32768.0]);
    assert_eq!((frame.sample_rate.get(), frame.channels.get()), (16000, 1));
    for size in [0, 1, 27, 28, 29, 33] {
        assert!(matches!(
            codec.decode(&encoded[..size], MonotonicTick(1)),
            Err(RemoteError::InvalidFrame)
        ));
    }
    for index in [0, 4, 19] {
        let mut damaged = encoded.clone();
        damaged[index] ^= 1;
        assert!(codec.decode(&damaged, MonotonicTick(1)).is_err());
    }
    let mut too_big = encoded;
    too_big.resize(28 + 65538, 0);
    assert!(codec.decode(&too_big, MonotonicTick(1)).is_err());
    assert!(codec.encode(seq, &NormalizedPcm(vec![])).is_err());
    assert!(codec.encode(seq, &NormalizedPcm(vec![0; 32769])).is_err());
}

#[test]
fn stream_accepts_only_authenticated_contiguous_frames_and_never_reopens_a_retired_session() {
    let vault = Vault::default();
    let verifier = PinVerifier(&vault);
    let mut remote = Remote::new(&vault, &verifier);
    let now = || MonotonicTick(1);
    let other = RemoteSession {
        peer: DeviceId(42),
        ..SOURCE
    };
    assert!(run(remote.receive(RemoteInput::Start(SOURCE), now)).is_err());
    run(remote.command(enable("111111"), now())).unwrap();
    assert!(matches!(
        run(remote.receive(pair(PHONE, "111111"), now)),
        Ok((
            Some(RemoteReply::Pairing {
                decision: PairingDecision::Accepted,
                ..
            }),
            None
        ))
    ));
    assert!(vault.0.lock().unwrap().is_none());
    assert!(run(remote.receive(RemoteInput::Start(other), now)).is_err());
    assert!(matches!(
        run(remote.receive(RemoteInput::Start(SOURCE), now)),
        Ok((
            Some(RemoteReply::Acknowledge {
                next_sequence: SequenceNo(0),
                ..
            }),
            None
        ))
    ));
    let audio = |n| {
        FrameCodec::new(SOURCE, TOKEN)
            .decode(
                &FrameCodec::new(SOURCE, TOKEN)
                    .encode(SequenceNo(n), &NormalizedPcm(vec![1, 2]))
                    .unwrap(),
                MonotonicTick(5),
            )
            .unwrap()
    };
    assert!(run(remote.receive(audio(1), now)).is_err());
    let RemoteInput::Audio { mut frame, .. } = audio(0) else {
        panic!()
    };
    frame.samples[0] = f32::NAN;
    assert!(
        run(remote.receive(
            RemoteInput::Audio {
                source: SOURCE,
                frame
            },
            now
        ))
        .is_err()
    );
    assert!(matches!(
        run(remote.receive(audio(0), now)),
        Ok((
            Some(RemoteReply::Acknowledge {
                source: SOURCE,
                next_sequence: SequenceNo(1)
            }),
            Some(AudioFrame {
                sequence: SequenceNo(0),
                ..
            })
        ))
    ));
    assert!(run(remote.receive(audio(0), now)).is_err());
    assert!(run(remote.receive(RemoteInput::Start(SOURCE), now)).is_err());
    let end = |source, n| RemoteInput::End {
        source,
        next_sequence: SequenceNo(n),
    };
    assert!(run(remote.receive(end(other, 1), now)).is_err());
    assert!(run(remote.receive(end(SOURCE, 2), now)).is_err());
    run(remote.receive(audio(1), now)).unwrap();
    run(remote.receive(end(SOURCE, 2), now)).unwrap();
    assert_eq!(remote.state(), RemoteState::Paired(PHONE));
    assert!(run(remote.receive(RemoteInput::Start(SOURCE), now)).is_err());
    let next = RemoteSession {
        session: SessionId(71),
        ..SOURCE
    };
    run(remote.receive(RemoteInput::Start(next), now)).unwrap();
    assert!(run(remote.receive(audio(0), now)).is_err());
    assert!(matches!(
        run(remote.command(RemoteCommand::Disconnect(PHONE), now())),
        Ok(Some(RemoteReply::Disconnect(PHONE)))
    ));
    assert_eq!(remote.state(), RemoteState::Offline);
}

#[test]
fn distributed_attempt_budget_spans_clock_boundaries_and_slow_verification_cannot_extend_expiry() {
    let vault = Vault::default();
    let verifier = PinVerifier(&vault);
    let mut remote = Remote::new(&vault, &verifier);
    run(remote.command(enable("000009"), MonotonicTick(59_000_000_000))).unwrap();
    for i in 0..20 {
        let at = MonotonicTick(59_999_999_990 + i);
        run(remote.receive(pair(DeviceId(i), "999999"), || at)).unwrap();
    }
    assert_eq!(remote.state(), RemoteState::Offline);
    run(remote.command(enable("000003"), MonotonicTick(80_000_000_000))).unwrap();
    let ticks = std::cell::Cell::new(119_999_999_999);
    assert!(matches!(
        run(remote.receive(pair(PHONE, "000003"), || MonotonicTick(
            ticks.replace(120_000_000_000)
        ))),
        Err(RemoteError::SessionExpired)
    ));
    assert_eq!(remote.state(), RemoteState::Offline);
}

#[test]
fn host_can_share_owned_vault_with_authenticator_and_retire_the_pairing_code() {
    use std::sync::Arc;
    let vault: Arc<dyn CredentialVault> = Arc::new(Vault::default());
    let verifier: Arc<dyn PairingAuthenticator> = Arc::new(PinVerifier(vault.clone()));
    let key = run(vault.store(SecretPurpose::RemotePairing, pin("024680"))).unwrap();
    assert_eq!(
        run(verifier.verify(key.clone(), pin("024680"))),
        Ok(PairingDecision::Accepted)
    );
    run(vault.remove(key.clone())).unwrap();
    assert_eq!(
        run(verifier.verify(key, pin("024680"))),
        Err(RemoteError::AuthenticationUnavailable)
    );
}

#[test]
fn configured_revocations_disconnect_only_the_affected_stream() {
    let vault = Vault::default();
    let verifier = PinVerifier(&vault);
    let mut remote = Remote::new(&vault, &verifier);
    let now = || MonotonicTick(1);
    run(remote.command(enable("111111"), now())).unwrap();
    run(remote.receive(pair(PHONE, "111111"), now)).unwrap();
    let revoke = |id| {
        RemoteCommand::Configure(RemoteConfig {
            enabled: true,
            revoked: vec![id],
            ..Default::default()
        })
    };
    assert!(
        run(remote.command(revoke(DeviceId(99)), now()))
            .unwrap()
            .is_none()
    );
    run(remote.receive(RemoteInput::Start(SOURCE), now)).unwrap();
    assert!(matches!(
        run(remote.command(revoke(PHONE), now())),
        Ok(Some(RemoteReply::Disconnect(PHONE)))
    ));
    assert_eq!(remote.state(), RemoteState::Offline);
    assert!(run(remote.receive(RemoteInput::Start(SOURCE), now)).is_err());
}
