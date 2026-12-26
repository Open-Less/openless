use super::*;
use openless_core::{remote_microphone::NativeMicrophone, remote_native::NativePake};
use serde_json::json;
#[path = "native_microphone_tls.rs"]
mod tls;

#[test]
fn native_pake_requires_same_code_direction_and_tls_channel() {
    for (wrong_pin, wrong_binding) in [(false, false), (true, false), (false, true)] {
        let (client, a) = NativePake::start(&SecretValue::new("123456"), false).unwrap();
        let (server, b) = NativePake::start(
            &SecretValue::new(if wrong_pin { "654321" } else { "123456" }),
            true,
        )
        .unwrap();
        let client = client.finish(&b, [7; 32]).unwrap();
        let server = server
            .finish(&a, if wrong_binding { [8; 32] } else { [7; 32] })
            .unwrap();
        assert_eq!(
            client.verify(&server.proof(true), true).is_ok(),
            !wrong_pin && !wrong_binding
        );
        assert!(
            client.verify(&client.proof(false), true).is_err(),
            "reflection is forbidden"
        );
        if !wrong_pin && !wrong_binding {
            server.verify(&client.proof(false), false).unwrap();
        }
    }
    let (pake, _) = NativePake::start(&SecretValue::new("123456"), false).unwrap();
    assert!(pake.finish(&[0; 65536], [0; 32]).is_err());
    assert!(NativePake::start(&SecretValue::new("12345x"), false).is_err());
}

#[tokio::test]
async fn native_pairing_budget_is_independent_bounded_and_not_reset_by_legacy_login() {
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let (backend, dir) = backend(runtime);
    let remote = &backend.services().remote_input;
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    for _ in 0..5 {
        remote
            .begin_native_pairing("192.168.1.8".into())
            .await
            .unwrap();
        let connection = SessionId::new();
        authenticate(remote.as_ref(), connection).await;
        remote.disconnect(connection).await.unwrap();
    }
    assert!(remote
        .begin_native_pairing("192.168.1.8".into())
        .await
        .is_err());
    for i in 0..15 {
        remote
            .begin_native_pairing(format!("192.168.2.{i}"))
            .await
            .unwrap();
    }
    assert!(remote
        .begin_native_pairing("192.168.3.1".into())
        .await
        .is_err());
    assert_eq!(remote.status().unwrap().connection_count, 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_real_tls_manual_qr_frames_stop_unbind_and_revoked_producer() {
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let (backend, dir) = backend(runtime.clone());
    let remote = backend.services().remote_input.clone();
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    let fixture = tls::NativeTlsFixture::new(remote.clone()).await;
    let pin = remote.read_pairing_pin().await.unwrap();
    let microphone = NativeMicrophone::default();
    assert_eq!(
        microphone.call(json!({"action":"status"})).await.unwrap()["state"],
        "WAIT_PEER"
    );
    let wrong_pin = if pin.expose_secret() == "000000" {
        "999999"
    } else {
        "000000"
    };
    assert!(microphone
        .call(json!({"action":"pair","endpoint":fixture.endpoint,"pair_code":wrong_pin}))
        .await
        .is_err());
    assert_eq!(remote.status().unwrap().connection_count, 0);
    assert!(runtime.frames.lock().unwrap().is_empty());
    assert!(microphone.call(json!({"action":"pair","endpoint":fixture.endpoint,"pair_code":pin.expose_secret(),"cert_sha256":"00".repeat(32)})).await.is_err());
    for invalid in [
        json!(true),
        json!(42),
        json!(null),
        json!([fixture.cert_sha256]),
    ] {
        assert!(microphone.call(json!({"action":"pair","endpoint":fixture.endpoint,"pair_code":pin.expose_secret(),"cert_sha256":invalid})).await.is_err(), "a present malformed QR pin must never downgrade to manual PAKE");
    }
    assert_eq!(remote.status().unwrap().connection_count, 0);
    for qr in [false, true] {
        let mut pair =
            json!({"action":"pair","endpoint":fixture.endpoint,"pair_code":pin.expose_secret()});
        if qr {
            pair["cert_sha256"] = json!(fixture.cert_sha256);
        }
        let state = microphone.call(pair).await.unwrap();
        assert_eq!(state["state"], "BOUND");
        let epoch = state["epoch"].as_u64().unwrap();
        microphone.call(json!({"action":"connect"})).await.unwrap();
        let started = microphone
            .call(json!({"action":"start","epoch":epoch}))
            .await
            .unwrap();
        let id: SessionId = serde_json::from_value(started["session_id"].clone()).unwrap();
        assert_eq!(
            microphone
                .call(json!({"action":"pcm","epoch":epoch,"pcm":"AQACAA=="}))
                .await
                .unwrap()["sequence"],
            0
        );
        assert_eq!(
            microphone
                .call(json!({"action":"pcm","epoch":epoch,"pcm":"AwAEAA=="}))
                .await
                .unwrap()["sequence"],
            1
        );
        if !qr {
            microphone
                .call(json!({"action":"stop","epoch":epoch}))
                .await
                .unwrap();
        }
        microphone.call(json!({"action":"unbind"})).await.unwrap();
        assert!(microphone
            .call(json!({"action":"pcm","epoch":epoch,"pcm":"AQACAA=="}))
            .await
            .is_err());
        assert!(microphone.call(json!({"action":"connect"})).await.is_err());
        for _ in 0..100 {
            if remote.status().unwrap().connection_count == 0 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert_eq!(remote.status().unwrap().connection_count, 0);
        let frames = runtime.frames.lock().unwrap();
        let actual: Vec<_> = frames
            .iter()
            .filter(|(session, _)| *session == id)
            .map(|(_, pcm)| pcm.clone())
            .collect();
        assert_eq!(actual, vec![vec![1, 0, 2, 0], vec![3, 0, 4, 0]]);
    }
    assert_eq!(runtime.audio_stop_count.load(Ordering::Acquire), 1);
    assert_eq!(runtime.audio_cancel_count.load(Ordering::Acquire), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_real_tls_reconnect_preserves_pairing_but_never_recording_or_sequence() {
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let (backend, dir) = backend(runtime.clone());
    let remote = backend.services().remote_input.clone();
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    let fixture = tls::NativeTlsFixture::new(remote.clone()).await;
    let sender = NativeMicrophone::default();
    let state = sender.call(json!({"action":"pair", "endpoint":fixture.endpoint, "pair_code":remote.read_pairing_pin().await.unwrap().expose_secret(), "cert_sha256":fixture.cert_sha256})).await.unwrap();
    let epoch = state["epoch"].as_u64().unwrap();
    let first = sender
        .call(json!({"action":"start","epoch":epoch}))
        .await
        .unwrap();
    sender
        .call(json!({"action":"pcm","epoch":epoch,"pcm":"AQACAA=="}))
        .await
        .unwrap();
    fixture.disconnect_clients();
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while remote.status().unwrap().connection_count != 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(sender
        .call(json!({"action":"heartbeat","epoch":epoch}))
        .await
        .is_err());
    let disconnected = sender.call(json!({"action":"status"})).await.unwrap();
    assert_eq!(disconnected["state"], "DISCONNECTED");
    assert_eq!(disconnected["recording"], false);
    let next = disconnected["epoch"].as_u64().unwrap();
    assert_ne!(epoch, next);
    fixture.permit_reconnect();
    // No new pair/code supplied: reconnect re-authenticates with the bound
    // in-memory code AND pinned CA, but does not issue a new start implicitly.
    sender.call(json!({"action":"connect"})).await.unwrap();
    assert_eq!(
        sender.call(json!({"action":"status"})).await.unwrap()["recording"],
        false
    );
    assert_eq!(runtime.audio_start_count.load(Ordering::Acquire), 1);
    let second = sender
        .call(json!({"action":"start","epoch":next}))
        .await
        .unwrap();
    assert_ne!(first["session_id"], second["session_id"]);
    assert!(sender
        .call(json!({"action":"pcm","epoch":epoch,"pcm":"AQACAA=="}))
        .await
        .is_err());
    assert_eq!(
        sender
            .call(json!({"action":"pcm","epoch":next,"pcm":"AQACAA=="}))
            .await
            .unwrap()["sequence"],
        0
    );
    sender
        .call(json!({"action":"stop","epoch":next}))
        .await
        .unwrap();
    sender.call(json!({"action":"unbind"})).await.unwrap();
    assert!(sender.call(json!({"action":"connect"})).await.is_err());
    assert_eq!(runtime.audio_cancel_count.load(Ordering::Acquire), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn explicit_reconnect_of_live_socket_cancels_without_finalize() {
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let (backend, dir) = backend(runtime.clone());
    let remote = backend.services().remote_input.clone();
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    let fixture = tls::NativeTlsFixture::new(remote.clone()).await;
    let sender = NativeMicrophone::default();
    let bound = sender.call(json!({"action":"pair","endpoint":fixture.endpoint,"pair_code":remote.read_pairing_pin().await.unwrap().expose_secret(),"cert_sha256":fixture.cert_sha256})).await.unwrap();
    let epoch = bound["epoch"].as_u64().unwrap();
    let first = sender
        .call(json!({"action":"start","epoch":epoch}))
        .await
        .unwrap();
    sender
        .call(json!({"action":"pcm","epoch":epoch,"pcm":"AQACAA=="}))
        .await
        .unwrap();
    let cancelled = sender
        .call(json!({"action":"disconnect","epoch":epoch}))
        .await
        .unwrap();
    let next = cancelled["epoch"].as_u64().unwrap();
    assert_ne!(epoch, next);
    sender.call(json!({"action":"connect"})).await.unwrap();
    assert_eq!(
        sender.call(json!({"action":"status"})).await.unwrap()["recording"],
        false
    );
    assert_eq!(runtime.audio_stop_count.load(Ordering::Acquire), 0);
    assert_eq!(runtime.audio_start_count.load(Ordering::Acquire), 1);
    assert!(sender
        .call(json!({"action":"pcm","epoch":epoch,"pcm":"AQACAA=="}))
        .await
        .is_err());
    let second = sender
        .call(json!({"action":"start","epoch":next}))
        .await
        .unwrap();
    assert_ne!(first["session_id"], second["session_id"]);
    sender.call(json!({"action":"unbind"})).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while runtime.audio_cancel_count.load(Ordering::Acquire) != 2 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(runtime.audio_stop_count.load(Ordering::Acquire), 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_unbind_interrupts_inflight_desktop_finalization() {
    let stop_started = Arc::new(tokio::sync::Notify::new());
    let runtime = Arc::new(FixtureRemoteRuntime {
        stop_started: Some(stop_started.clone()),
        release_stop: Some(Arc::new(tokio::sync::Notify::new())),
        ..FixtureRemoteRuntime::default()
    });
    let (backend, dir) = backend(runtime.clone());
    let remote = backend.services().remote_input.clone();
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    let fixture = tls::NativeTlsFixture::new(remote.clone()).await;
    let sender = Arc::new(NativeMicrophone::default());
    let state = sender.call(json!({"action":"pair","endpoint":fixture.endpoint,"pair_code":remote.read_pairing_pin().await.unwrap().expose_secret()})).await.unwrap();
    let epoch = state["epoch"].as_u64().unwrap();
    sender
        .call(json!({"action":"start","epoch":epoch}))
        .await
        .unwrap();
    sender
        .call(json!({"action":"pcm","epoch":epoch,"pcm":"AQACAA=="}))
        .await
        .unwrap();
    let other = sender.clone();
    let stopping =
        tokio::spawn(async move { other.call(json!({"action":"stop","epoch":epoch})).await });
    tokio::time::timeout(std::time::Duration::from_secs(2), stop_started.notified())
        .await
        .unwrap();
    tokio::time::timeout(
        std::time::Duration::from_secs(2),
        sender.call(json!({"action":"unbind"})),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(stopping.await.unwrap().is_err());
    for _ in 0..100 {
        if remote.status().unwrap().connection_count == 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert_eq!(remote.status().unwrap().connection_count, 0);
    assert_eq!(runtime.audio_cancel_count.load(Ordering::Acquire), 1);
    assert!(sender.call(json!({"action":"connect"})).await.is_err());
    let _ = std::fs::remove_dir_all(dir);
}

/// Host JNI/C ABI driver uses the real sender, TLS, shared desktop axum adapter,
/// and production RemoteInputService. Only microphone PCM and ASR/editor are fixtures.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires external real JNI/C ABI driver"]
async fn native_microphone_bridge_fixture() {
    let path = std::path::PathBuf::from(std::env::var("OPENLESS_NATIVE_FIXTURE").unwrap());
    let runtime = Arc::new(FixtureRemoteRuntime::default());
    let (backend, dir) = backend(runtime.clone());
    let remote = backend.services().remote_input.clone();
    remote
        .configure(RemoteInputConfig {
            enabled: true,
            port: 8443,
        })
        .await
        .unwrap();
    let fixture = tls::NativeTlsFixture::new(remote.clone()).await;
    std::fs::write(&path,serde_json::to_vec(&json!({"endpoint":fixture.endpoint,"pair_code":remote.read_pairing_pin().await.unwrap().expose_secret(),"cert_sha256":fixture.cert_sha256})).unwrap()).unwrap();
    let done = path.with_extension("done");
    tokio::time::timeout(std::time::Duration::from_secs(120), async {
        while !done.exists() {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        while remote.status().unwrap().connection_count != 0 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(runtime.frames.lock().unwrap().len(), 8);
    assert_eq!(runtime.audio_stop_count.load(Ordering::Acquire), 2);
    assert_eq!(runtime.audio_cancel_count.load(Ordering::Acquire), 3);
    std::fs::write(
        path.with_extension("stats"),
        b"8 frames, 2 explicit stops, 3 cancels (including live reconnect), 0 connections",
    )
    .unwrap();
    let _ = std::fs::remove_dir_all(dir);
}
