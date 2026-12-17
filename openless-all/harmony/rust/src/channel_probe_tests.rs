//! Real loopback HTTP probes through the same dispatcher used by the N-API bridge.
use super::*;
use std::io::{Read, Write};
use std::time::{Duration, Instant};

#[test]
fn saved_llm_channel_probe_reaches_http_and_records_success_and_auth_failure() {
    let directory = std::env::temp_dir().join(format!(
        "openless-channel-probe-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let runtime = Arc::new(tokio::runtime::Runtime::new().unwrap());
    let host = build_host(directory.join("data"), directory.join("cache"), runtime).unwrap();
    let channel = dispatch(
        &host,
        "create_channel",
        json!({"kind":"llm", "providerType":"openai", "name":"Probe fixture"}),
    )
    .unwrap();
    let id = channel.as_str().or_else(|| channel["id"].as_str()).unwrap();
    let before = host.backend.snapshot().credentials;
    for (status, body, expected) in [
        (
            "200 OK",
            "data: {\"choices\":[{\"delta\":{\"content\":\"OK\"}}]}\n\ndata: [DONE]\n\n",
            true,
        ),
        (
            "401 Unauthorized",
            r#"{"error":{"message":"Invalid API key","type":"invalid_api_key"}}"#,
            false,
        ),
    ] {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        std::thread::sleep(Duration::from_millis(10))
                    }
                    Err(error) => panic!("probe did not reach loopback server: {error}"),
                }
            };
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = Vec::new();
            let mut buffer = [0_u8; 8192];
            loop {
                let count = stream.read(&mut buffer).unwrap();
                assert!(count > 0);
                request.extend_from_slice(&buffer[..count]);
                if let Some(end) = request.windows(4).position(|part| part == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&request[..end]);
                    let length: usize = headers
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|value| value.trim().parse().ok())
                        })
                        .unwrap_or(0);
                    if request.len() >= end + 4 + length {
                        break;
                    }
                }
            }
            write!(stream, "HTTP/1.1 {status}\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            String::from_utf8(request).unwrap()
        });
        for (account, value) in [
            ("ark.endpoint", endpoint.as_str()),
            ("ark.model_id", "fixture-model"),
            ("ark.api_key", "fixture-key-not-real"),
        ] {
            dispatch(
                &host,
                "set_credential",
                json!({"account":account,"provider":id,"value":value}),
            )
            .unwrap();
        }
        let result = dispatch(
            &host,
            "validate_provider_credentials",
            json!({"kind":"llm", "channelId":id}),
        );
        let request = server.join().unwrap();
        assert!(
            request.starts_with("POST /v1/chat/completions "),
            "{request}"
        );
        assert!(request
            .to_ascii_lowercase()
            .contains("authorization: bearer fixture-key-not-real"));
        assert!(request.contains("fixture-model"));
        let ok = result.map(|value| value["ok"] == true).unwrap_or(false);
        assert_eq!(ok, expected);
        dispatch(
            &host,
            "record_channel_test",
            json!({"kind":"llm","id":id,"ok":ok,"latencyMs":1,"error":null}),
        )
        .unwrap();
        let channels = dispatch(&host, "list_channels", json!({"kind":"llm"})).unwrap();
        let saved = channels
            .as_array()
            .unwrap()
            .iter()
            .find(|channel| channel["id"] == id)
            .unwrap();
        assert_eq!(saved["lastTest"]["ok"], expected);
    }
    assert_eq!(
        host.backend.snapshot().credentials.active_llm_provider,
        before.active_llm_provider
    );
    drop(host);
    std::fs::remove_dir_all(directory).unwrap();
}
