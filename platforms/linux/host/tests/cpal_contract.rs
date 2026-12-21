#![cfg(target_os = "linux")]

use std::sync::Arc;

use openless_core::{
    AudioConsumer, AudioRecorder, BackendError, DictationContext, RecordingProgressSink, SessionId,
};
use openless_linux_host::LinuxCpalRecorder;

struct NoopConsumer;

impl AudioConsumer for NoopConsumer {
    fn consume_pcm_chunk(&self, _pcm: &[u8]) {}
}

struct NoopProgress;

impl RecordingProgressSink for NoopProgress {
    fn publish_level(&self, _elapsed_ms: u64, _level: f32) -> Result<(), BackendError> {
        Ok(())
    }
}

/// Exercise native cpal input device discovery and stream teardown.
#[tokio::test]
#[ignore = "requires a Linux audio host; run explicitly on the native runner"]
async fn cpal_device_discovery_and_lifecycle_are_classified() {
    let recorder = LinuxCpalRecorder::new(None);
    let result = recorder
        .start(
            SessionId::new(),
            Arc::new(DictationContext::default()),
            Arc::new(NoopConsumer),
            Arc::new(NoopProgress),
        )
        .await;

    match result {
        Ok(recording) => {
            recording
                .stop()
                .await
                .expect("native cpal recording should stop cleanly");
        }
        Err(error) => assert!(
            matches!(
                error.code,
                openless_core::BackendErrorCode::Platform
                    | openless_core::BackendErrorCode::PermissionDenied
                    | openless_core::BackendErrorCode::Unsupported
            ),
            "unexpected native cpal error: {error:?}"
        ),
    }
}

fn pactl(args: &[&str]) -> String {
    let result = std::process::Command::new("pactl")
        .args(args)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "pactl {args:?} failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap().trim().to_owned()
}

/// Run only through platforms/linux/scripts/test-input-inventory.sh --audio.
/// Its server has a null sink and no hardware modules. The microphone is a
/// remap of that sink's monitor, so starting too early feeds our chime to ASR.
#[tokio::test]
#[ignore = "requires a private PulseAudio fixture with no hardware modules"]
async fn isolated_pulse_session_owns_feedback_and_restores_only_the_original_sink() {
    use openless_core::{ports::CapturedPcm, CaptureFeedback, StartCue};
    use std::time::Duration;

    let sandbox =
        std::env::var("OPENLESS_AUDIO_FIXTURE").expect("run through the Linux audio script");
    assert_eq!(
        std::env::var("PULSE_SERVER").unwrap(),
        format!("unix:{sandbox}/pulse/native")
    );
    assert_eq!(pactl(&["get-default-sink"]), "ol_qa");
    assert_eq!(pactl(&["get-default-source"]), "ol_fixture");
    let mute = |sink: &str| pactl(&["get-sink-mute", sink]);
    assert_eq!(mute("ol_qa"), "Mute: no");

    let mut context = DictationContext::default();
    context.recording.feedback = CaptureFeedback {
        cue: StartCue::Required,
        mute_output: true,
    };
    context.recording.audio_processing = Default::default();
    context.recording.aec_reference_device_name = "off".into();
    context.recording.audio_processing.echo_cancellation_enabled = false;
    context.recording.archive_enabled = false;
    context.recording.archive_required = false;
    let recorder = LinuxCpalRecorder::new(Some("OpenLessFixture".into()));
    let pcm = Arc::new(CapturedPcm::default());
    let recording = recorder
        .start(
            SessionId::new(),
            Arc::new(context.clone()),
            pcm.clone(),
            Arc::new(NoopProgress),
        )
        .await
        .expect("start a real CPAL input stream after the cue");
    assert_eq!(mute("ol_qa"), "Mute: yes");
    for _ in 0..100 {
        if pcm.duration_ms() >= 250 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        pcm.duration_ms() >= 250,
        "the virtual microphone must actually deliver frames"
    );
    let secondary = pactl(&["load-module", "module-null-sink", "sink_name=ol_other"]);
    pactl(&["set-sink-mute", "ol_other", "1"]);
    pactl(&["set-default-sink", "ol_other"]);
    recording.stop().await.unwrap();
    assert_eq!(mute("ol_qa"), "Mute: no");
    assert_eq!(mute("ol_other"), "Mute: yes");
    let peak = pcm
        .snapshot()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs())
        .max()
        .unwrap();
    assert!(peak < 128, "cue leaked into microphone, peak {peak}");
    eprintln!(
        "native microphone delivered {}ms, peak {peak}",
        pcm.duration_ms()
    );

    // A pre-muted device must stay muted. Dropping the asynchronous result
    // without stop() must still close the driver and release the feedback lease.
    context.recording.feedback.cue = StartCue::Off;
    let recording = recorder
        .start(
            SessionId::new(),
            Arc::new(context.clone()),
            Arc::new(NoopConsumer),
            Arc::new(NoopProgress),
        )
        .await
        .unwrap();
    drop(recording);
    for _ in 0..100 {
        if !openless_desktop_audio::CaptureLease::active() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!openless_desktop_audio::CaptureLease::active());
    assert_eq!(mute("ol_other"), "Mute: yes");
    pactl(&["set-default-sink", "ol_qa"]);
    pactl(&["unload-module", &secondary]);
    // The driver can be ready when a required archive fails. It must
    // finish closing before this call returns and the next session opens.
    let mut required = context.clone();
    required.recording.archive_enabled = true;
    required.recording.archive_processed = true;
    required.recording.archive_required = true;
    let error = recorder
        .start(
            SessionId::new(),
            Arc::new(required),
            Arc::new(NoopConsumer),
            Arc::new(NoopProgress),
        )
        .await
        .err()
        .expect("missing archive directory");
    assert_eq!(error.code, openless_core::BackendErrorCode::Persistence);
    assert!(!openless_desktop_audio::CaptureLease::active());
    assert_eq!(mute("ol_qa"), "Mute: no");

    let held = recorder
        .start(
            SessionId::new(),
            Arc::new(context.clone()),
            Arc::new(NoopConsumer),
            Arc::new(NoopProgress),
        )
        .await
        .unwrap();
    assert_eq!(mute("ol_qa"), "Mute: yes");
    pactl(&["set-sink-mute", "ol_qa", "0"]);
    assert_eq!(mute("ol_qa"), "Mute: no");
    pactl(&["set-sink-mute", "ol_qa", "1"]);
    held.stop().await.unwrap();
    assert_eq!(
        mute("ol_qa"),
        "Mute: yes",
        "a user remute must survive teardown"
    );
    pactl(&["set-sink-mute", "ol_qa", "0"]);

    let recording = recorder
        .start(
            SessionId::new(),
            Arc::new(context.clone()),
            Arc::new(NoopConsumer),
            Arc::new(NoopProgress),
        )
        .await
        .unwrap();
    assert_eq!(mute("ol_qa"), "Mute: yes");
    drop(recording);
    for _ in 0..100 {
        if !openless_desktop_audio::CaptureLease::active() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(mute("ol_qa"), "Mute: no");
    assert!(!openless_desktop_audio::CaptureLease::active());
    let (fail, mut faults) = tokio::sync::mpsc::unbounded_channel();
    struct Observe(tokio::sync::mpsc::UnboundedSender<BackendError>);
    impl RecordingProgressSink for Observe {
        fn publish_level(&self, _: u64, _: f32) -> Result<(), BackendError> {
            Ok(())
        }
        fn publish(&self, event: openless_core::RecordingEvent) -> Result<(), BackendError> {
            if let openless_core::RecordingEvent::Fatal(error) = event {
                self.0.send(error).unwrap();
            }
            Ok(())
        }
    }
    let recording = recorder
        .start(
            SessionId::new(),
            Arc::new(context.clone()),
            Arc::new(NoopConsumer),
            Arc::new(Observe(fail)),
        )
        .await
        .unwrap();
    let modules = pactl(&["list", "short", "modules"]);
    let remap = modules
        .lines()
        .find(|line| line.contains("source_name=ol_fixture"))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap();
    pactl(&["unload-module", remap]);
    let failure = tokio::time::timeout(Duration::from_secs(5), faults.recv())
        .await
        .expect("device removal must reach Core without waiting for a stop")
        .expect("fatal event");
    let terminal = recording.stop().await.unwrap_err();
    assert_eq!(failure.code, terminal.code);
    assert!(faults.try_recv().is_err());
    // Without a real source PulseAudio makes the monitor its new default.
    // Never capture the desktop on the next hotkey.
    let error = recorder
        .start(
            SessionId::new(),
            Arc::new(context),
            Arc::new(NoopConsumer),
            Arc::new(NoopProgress),
        )
        .await
        .err()
        .expect("a monitor cannot stand in for the removed microphone");
    assert_eq!(error.code, openless_core::BackendErrorCode::InvalidState);
    assert_eq!(mute("ol_qa"), "Mute: no");
    assert!(!openless_desktop_audio::CaptureLease::active());
}

/// The launcher owns two successive local PipeWire servers on the same socket.
#[test]
#[ignore = "requires the private PipeWire launcher in test-input-inventory.sh"]
fn isolated_pipewire_replaced_server_is_not_unmuted() {
    let home = std::env::var("OPENLESS_AUDIO_FIXTURE").expect("requires private server");
    assert_eq!(std::env::var("XDG_RUNTIME_DIR").unwrap(), home);
    assert!(std::env::var_os("PULSE_SERVER").is_none());
    let active = || {
        let result = std::process::Command::new("wpctl")
            .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
            .output()
            .unwrap();
        assert!(result.status.success());
        String::from_utf8(result.stdout)
            .unwrap()
            .contains("[MUTED]")
    };
    let lease = || {
        openless_desktop_audio::CaptureLease::begin(
            openless_core::CaptureFeedback::microphone(false, true),
            || false,
        )
        .unwrap()
    };
    assert!(!active());
    let first = lease();
    assert!(active());
    drop(first);
    assert!(!active());

    let old = lease();
    assert!(active());
    let dir = std::path::PathBuf::from(home);
    std::fs::write(dir.join("restart"), []).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !dir.join("replaced").is_file() {
        assert!(
            std::time::Instant::now() < deadline,
            "replacement server timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(active());
    drop(old);
    assert!(active(), "the new server's mute belongs to the user");
}
