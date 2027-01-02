use futures::{FutureExt, executor::block_on, future::poll_fn};
use openless_dictation_contract::{AudioCapture, AudioError, AudioPlayback, EchoReference};
use openless_os_common::audio::*;
use openless_values::{NormalizedPcm, OperationId, SequenceNo, SessionId, Stream};
use std::{
    pin::Pin,
    sync::{Arc, Mutex, Weak},
    task::{Context, Poll},
};

#[derive(Clone, Default)]
struct Device {
    source: Arc<Mutex<Option<(Source, Input, Fault)>>>,
    selected: Arc<Mutex<Option<String>>>,
    output: Arc<Mutex<Option<Output>>>,
    active: Arc<Mutex<Weak<()>>>,
}
impl Device {
    fn lease(&self) -> Lease {
        let active = Arc::new(());
        *self.active.lock().unwrap() = Arc::downgrade(&active);
        Box::new(active)
    }
    fn send(&self, source: Source, samples: Vec<f32>) {
        let mut endpoint = self.source.lock().unwrap();
        let (actual, input, _) = endpoint.as_mut().unwrap();
        assert_eq!(*actual, source);
        input.push(openless_values::MonotonicTick(120), 48000, 2, samples);
    }
}
impl Driver for Device {
    fn select(&self, id: Option<String>) -> Result<(), AudioError> {
        *self.selected.lock().unwrap() = id;
        Ok(())
    }
    fn microphones(&self) -> Result<Vec<Microphone>, AudioError> {
        Ok(vec![Microphone {
            id: "mic:3".into(),
            is_default: true,
            name: "Monitor stand microphone".into(),
        }])
    }
    fn record(&self, source: Source, input: Input, fault: Fault) -> Result<Lease, AudioError> {
        *self.source.lock().unwrap() = Some((source, input, fault));
        Ok(self.lease())
    }
    fn play(&self, output: Output, on_fault: Fault) -> Result<Lease, AudioError> {
        *self.output.lock().unwrap() = Some(output);
        Ok(Box::new((self.lease(), on_fault)))
    }
}

#[test]
fn recording_is_bounded_and_release_on_loss_does_not_reopen_another_route() {
    let dev = Device::default();
    let audio = Audio::new(dev.clone());
    let current = audio.microphones().unwrap();
    assert_eq!(current[0].id, "mic:3");
    assert!(current[0].is_default);
    let mut input = audio.capture(SessionId(11));
    dev.send(Source::Microphone, vec![0.25, -0.75]);
    let frame = block_on(poll_fn(|cx| input.as_mut().poll_next(cx)))
        .unwrap()
        .unwrap();
    assert_eq!((frame.channels.get(), frame.sample_rate.get()), (2, 48000));
    assert_eq!(frame.samples, [0.25, -0.75]);
    assert_eq!(frame.timestamp.0, 120);
    assert!(!frame.discontinuity);
    for _ in 0..500 {
        dev.send(Source::Microphone, vec![0., 0.]);
    }
    let mut prev = frame.sequence;
    while let Some(Some(Ok(f))) = poll_fn(|cx| input.as_mut().poll_next(cx)).now_or_never() {
        prev = f.sequence;
    }
    dev.send(Source::Microphone, vec![1., 1.]);
    let frame = block_on(poll_fn(|cx| input.as_mut().poll_next(cx)))
        .unwrap()
        .unwrap();
    assert!(frame.discontinuity && frame.sequence > SequenceNo(prev.0 + 1));
    (dev.source.lock().unwrap().as_mut().unwrap().2)(AudioError::DeviceLost);
    assert_eq!(
        block_on(poll_fn(|cx| input.as_mut().poll_next(cx))),
        Some(Err(AudioError::DeviceLost))
    );
    assert!(block_on(poll_fn(|cx| input.as_mut().poll_next(cx))).is_none());
    assert!(dev.active.lock().unwrap().upgrade().is_none());

    let capture: &dyn AudioCapture = &audio;
    assert_eq!(
        capture.microphones().unwrap()[0].name,
        "Monitor stand microphone"
    );
    assert_eq!(capture.select(Some("missing")), Err(AudioError::DeviceLost));
    capture.select(Some("Monitor stand microphone")).unwrap();
    assert_eq!(dev.selected.lock().unwrap().as_deref(), Some("mic:3"));
    capture.select(Some("mic:3")).unwrap();
    assert_eq!(dev.selected.lock().unwrap().as_deref(), Some("mic:3"));
    let mut levels = capture.meter();
    dev.send(Source::Preview, vec![-0.5, 0.25]);
    assert_eq!(
        block_on(poll_fn(|cx| levels.as_mut().poll_next(cx))),
        Some(Ok(500))
    );
    drop(levels);
    assert!(dev.active.lock().unwrap().upgrade().is_none());
    let mut reference = audio.reference(SessionId(12));
    dev.send(Source::Reference, vec![0.125, -0.125]);
    assert_eq!(
        block_on(poll_fn(|cx| reference.as_mut().poll_next(cx)))
            .unwrap()
            .unwrap()
            .samples,
        [0.125, -0.125]
    );
    drop(reference);
    assert!(dev.active.lock().unwrap().upgrade().is_none());
}

struct Clip(Option<Vec<i16>>, bool);
impl Stream for Clip {
    type Item = Result<NormalizedPcm, AudioError>;
    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if let Some(pcm) = self.0.take() {
            return Poll::Ready(Some(Ok(NormalizedPcm(pcm))));
        }
        if self.1 {
            Poll::Pending
        } else {
            Poll::Ready(None)
        }
    }
}

#[test]
fn playback_converts_mono_to_the_hardware_rate_drains_and_cancels_only_its_own_operation() {
    let dev = Device::default();
    let audio = Audio::new(dev.clone());
    let op = OperationId(17);
    let mut done = audio.play(op, Box::pin(Clip(Some(vec![16384, -16384]), false)));
    assert!(done.as_mut().now_or_never().is_none());
    let mut stereo = [0f32; 12];
    dev.output
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .fill(32000, 2, &mut stereo);
    assert_eq!(
        stereo,
        [0.5, 0.5, 0.5, 0.5, -0.5, -0.5, -0.5, -0.5, 0., 0., 0., 0.]
    );
    dev.output
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .fill(32000, 2, &mut stereo);
    assert_eq!(stereo, [0.; 12]);
    assert_eq!(done.now_or_never(), Some(Ok(())));
    assert!(dev.active.lock().unwrap().upgrade().is_none());
    let seek = OperationId(28);
    let mut rendered = audio.play(seek, Box::pin(Clip(Some(vec![42; 1600]), true)));
    assert!(rendered.as_mut().now_or_never().is_none());
    assert_eq!(audio.position_ms(seek), Some(0));
    dev.output
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .fill(32000, 2, &mut [0f32; 3200]);
    assert_eq!(audio.position_ms(seek), Some(50));
    block_on(audio.stop(seek)).unwrap();
    assert_eq!(rendered.now_or_never(), Some(Err(AudioError::Interrupted)));
    assert_eq!(audio.position_ms(seek), None);
    let mut waiting = audio.play(OperationId(18), Box::pin(Clip(None, true)));
    assert!(waiting.as_mut().now_or_never().is_none());
    block_on(audio.stop(op)).unwrap();
    assert!(waiting.as_mut().now_or_never().is_none());
    block_on(audio.stop(OperationId(18))).unwrap();
    assert!(dev.active.lock().unwrap().upgrade().is_none());
    assert_eq!(waiting.now_or_never(), Some(Err(AudioError::Interrupted)));
}
