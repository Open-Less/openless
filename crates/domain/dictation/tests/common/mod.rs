pub use openless_dictation_contract::*;
pub use openless_domain_dictation::*;
pub use openless_providers_contract::*;
pub use openless_values::*;

pub const ID: SessionId = SessionId(1);
pub fn target() -> DictationTarget {
    DictationTarget {
        style: StyleTarget::Automatic,
        translate_to: None,
    }
}
pub fn start(settings: Settings) -> Engine {
    let mut engine = Engine::new(settings).unwrap();
    engine
        .command(DictationCommand::Start {
            activation: Activation::Manual,
            target: target(),
        })
        .unwrap();
    engine
}
pub fn frame(seq: u64, samples: Vec<f32>) -> AudioFrame {
    AudioFrame {
        sequence: SequenceNo(seq),
        timestamp: MonotonicTick(seq * 10_000_000),
        sample_rate: 16000.try_into().unwrap(),
        channels: 1.try_into().unwrap(),
        samples,
        discontinuity: false,
    }
}
pub fn next(engine: &mut Engine) -> Request {
    let request = engine.next_request(|_| None).unwrap();
    assert!(request.is_some(), "Expected queued provider work");
    request.unwrap()
}

pub fn reply(engine: &mut Engine, request: &Request, text: &str) {
    engine
        .update(
            request.session,
            request.sequence,
            TextUpdate {
                segment: 0,
                text: text.into(),
                status: TextStatus::Final,
            },
        )
        .unwrap();
    engine
        .complete(request.session, request.sequence, Ok(()))
        .unwrap();
}
