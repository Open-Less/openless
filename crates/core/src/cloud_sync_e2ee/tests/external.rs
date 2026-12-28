use super::*;
mod lifecycle;
mod refusals;
const PEER: &str = "22222222-2222-4222-8222-222222222222";

#[derive(Default)]
struct Object {
    bytes: Vec<u8>,
    commits: usize,
    puts: usize,
    unchanged: usize,
    reads: usize,
    hold_put: Option<Arc<tokio::sync::Notify>>,
    lose_response: bool,
    fail_receipt: bool,
    fail_next_read: bool,
    failed_at: Option<std::time::Instant>,
    retry_delay: Option<std::time::Duration>,
    reject_put: Option<u16>,
    retry_after: bool,
    redirect_after_commit: bool,
    authorization: Option<String>,
}

impl Object {
    fn tag(&self) -> String {
        format!("\"v{}\"", self.commits)
    }

    fn respond(&mut self, header: &str, body: &[u8]) -> Option<Vec<u8>> {
        let field = |name: &str| {
            header
                .lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.trim())
        };
        let tag = self.tag();
        let code = if self
            .authorization
            .as_deref()
            .is_some_and(|expected| field("authorization") != Some(expected))
        {
            401
        } else if header.starts_with("PROPFIND / ") {
            207
        } else if header.starts_with("DELETE /object.dat ") {
            self.bytes.clear();
            204
        } else if header.starts_with("GET /object.dat ") {
            self.reads += 1;
            if let Some(start) = self.failed_at.take() {
                self.retry_delay = Some(start.elapsed());
            }
            if std::mem::take(&mut self.fail_next_read) {
                self.failed_at = Some(std::time::Instant::now());
                500
            } else if self.bytes.is_empty() {
                404
            } else if field("if-none-match") == Some(tag.as_str()) {
                self.unchanged += 1;
                304
            } else {
                200
            }
        } else if header.starts_with("PUT /object.dat ") {
            self.puts += 1;
            let valid = if self.bytes.is_empty() {
                field("if-none-match") == Some("*") && field("if-match").is_none()
            } else {
                field("if-match") == Some(tag.as_str()) && field("if-none-match").is_none()
            };
            if let Some(code) = self.reject_put {
                code
            } else if valid && !body.is_empty() {
                self.bytes = body.to_vec();
                self.commits += 1;
                if std::mem::take(&mut self.fail_receipt) {
                    self.fail_next_read = true;
                }
                if std::mem::take(&mut self.lose_response) {
                    return None;
                }
                if self.redirect_after_commit {
                    303
                } else {
                    201
                }
            } else {
                412
            }
        } else {
            405
        };
        let payload = if code == 200 {
            self.bytes.as_slice()
        } else {
            &[]
        };
        let extra = match code {
            303 => "Location: /not-the-object\r\n",
            403 | 429 if self.retry_after => "Retry-After: 60\r\n",
            _ => "",
        };
        let mut reply = format!(
            "HTTP/1.1 {code} Test\r\n{extra}Connection: close\r\nETag: {}\r\nContent-Length: {}\r\n\r\n",
            self.tag(),
            payload.len()
        )
        .into_bytes();
        reply.extend_from_slice(payload);
        Some(reply)
    }
}

struct Dav {
    config: ExternalSyncConfig,
    object: Arc<Mutex<Object>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Dav {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Dav {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let config = ExternalSyncConfig {
            provider: ExternalSyncProvider::WebDav,
            endpoint: format!("https://{}/object.dat", listener.local_addr().unwrap()),
            username: "openless-external-loopback-fixture".into(),
            secret: "fixture-app-password".into(),
            region: String::new(),
            branch: String::new(),
            session_token: String::new(),
        };
        let object = Arc::new(Mutex::new(Object::default()));
        let state = object.clone();
        let task = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let state = state.clone();
                tokio::spawn(async move {
                    let mut request = Vec::new();
                    let mut buf = [0; 8192];
                    loop {
                        let Ok(n) = socket.read(&mut buf).await else {
                            return;
                        };
                        if n == 0 || request.len() > 1024 * 1024 {
                            return;
                        }
                        request.extend_from_slice(&buf[..n]);
                        let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") else {
                            continue;
                        };
                        let head = String::from_utf8_lossy(&request[..end]);
                        let length = head
                            .lines()
                            .filter_map(|l| l.split_once(':'))
                            .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                            .and_then(|(_, v)| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        let body = &request[end + 4..];
                        if body.len() < length {
                            continue;
                        }
                        let (reply, hold) = {
                            let mut object = state.lock().unwrap();
                            let reply = object.respond(&head, &body[..length]);
                            let hold = head
                                .starts_with("PUT ")
                                .then(|| object.hold_put.take())
                                .flatten();
                            (reply, hold)
                        };
                        if let Some(arrived) = hold {
                            arrived.notify_one();
                            let _ = socket.read(&mut buf).await;
                            return;
                        }
                        if let Some(bytes) = reply {
                            let _ = socket.write_all(&bytes).await;
                        }
                        return;
                    }
                });
            }
        });
        Self {
            config,
            object,
            task,
        }
    }

    async fn join(&self, client: &Fixture) -> ExternalSyncStatus {
        client
            .service
            .external_configure(self.config.clone(), PASSWORD.into(), false, true)
            .await
            .unwrap()
    }

    fn writes(&self) -> (usize, usize) {
        let object = self.object.lock().unwrap();
        (object.puts, object.commits)
    }
}

fn preference(client: &Fixture, id: &str) -> Value {
    client
        .data
        .documents
        .lock()
        .unwrap()
        .documents
        .iter()
        .find(|d| d.id == id)
        .unwrap()
        .value
        .clone()
}

fn add_preference(client: &Fixture) {
    client
        .data
        .documents
        .lock()
        .unwrap()
        .documents
        .push(LogicalDocument {
            id: "futureSidebar".into(),
            kind: DocumentKind::Preferences,
            schema_version: 1,
            value: json!("private-sidebar"),
        });
    client.data.generation.fetch_add(1, Ordering::AcqRel);
}

#[tokio::test]
async fn joining_requires_consent_password_and_review_of_the_current_object() {
    let server = Server::start().await;
    let dav = Dav::start().await;
    let a = Fixture::new(&server).await;
    let b = Fixture::with_device(&server, false, Some(PEER)).await;
    assert!(a
        .service
        .external_configure(dav.config.clone(), PASSWORD.into(), false, false)
        .await
        .is_err());
    assert_eq!(dav.object.lock().unwrap().reads, 0);
    assert_eq!(dav.writes(), (0, 0));
    a.data.edit("private-first-layout");
    let created = dav.join(&a).await;
    assert!(created.enabled && created.review.is_none() && created.last_success.is_some());
    assert_eq!(dav.writes(), (1, 1));
    let bytes = dav.object.lock().unwrap().bytes.clone();
    let wire = String::from_utf8_lossy(&bytes);
    for text in [
        "private-first-layout",
        "fixture-channel",
        PASSWORD,
        &dav.config.secret,
    ] {
        assert!(!wire.contains(text));
    }
    let store = object_store::open_loopback(&dav.config).unwrap();
    let password =
        openless_sync_client::crypto::NormalizedPassword::new(SecretInput::new(PASSWORD.into()))
            .unwrap();
    let (image, _) = portable::unlock(store.identity(), &bytes, &password).unwrap();
    assert!(image
        .documents
        .documents
        .iter()
        .any(|d| d.value == json!("private-first-layout")));

    let wrong = Fixture::new(&server).await;
    assert!(wrong
        .service
        .external_configure(
            dav.config.clone(),
            "{{SECRET_ujgu2elr}}".into(),
            false,
            true
        )
        .await
        .is_err());
    assert_eq!(
        preference(&wrong, "futureLayout"),
        json!("private-fixture-history")
    );
    b.data.edit("private-local-layout");
    add_preference(&b);
    let stale = dav.join(&b).await.review.unwrap();
    assert_eq!(
        preference(&b, "futureLayout"),
        json!("private-local-layout")
    );
    assert_eq!(dav.writes(), (1, 1));

    a.data.edit("private-newer-layout");
    a.service.external_sync_now().await.unwrap();
    let before = dav.writes();
    assert_eq!(before, (2, 2));
    assert!(b
        .service
        .external_resolve(stale.clone(), ExternalChoice::Local)
        .await
        .is_err());
    assert_eq!(dav.writes(), before);
    assert_eq!(
        preference(&b, "futureLayout"),
        json!("private-local-layout")
    );
    let _ = b.service.external_sync_now().await;
    let current = b.service.external_status().review.unwrap();
    assert_ne!(stale, current);
    b.service
        .external_resolve(current, ExternalChoice::Remote)
        .await
        .unwrap();
    assert_eq!(
        preference(&b, "futureLayout"),
        json!("private-newer-layout")
    );
    assert_eq!(preference(&b, "futureSidebar"), json!("private-sidebar"));
    a.service.external_sync_now().await.unwrap();
    assert_eq!(preference(&a, "futureSidebar"), json!("private-sidebar"));
}

#[tokio::test]
async fn separate_edits_converge_and_lost_put_response_does_not_duplicate_a_write() {
    let server = Server::start().await;
    let dav = Dav::start().await;
    let a = Fixture::new(&server).await;
    let b = Fixture::with_device(&server, false, Some(PEER)).await;
    dav.join(&a).await;
    b.data.edit("local-before-join");
    let review = dav.join(&b).await.review.unwrap();
    b.service
        .external_resolve(review, ExternalChoice::Remote)
        .await
        .unwrap();
    a.data.edit("private-shared-layout");
    add_preference(&b);
    a.service.external_sync_now().await.unwrap();
    b.service.external_sync_now().await.unwrap();
    a.service.external_sync_now().await.unwrap();
    for client in [&a, &b] {
        assert_eq!(
            preference(client, "futureLayout"),
            json!("private-shared-layout")
        );
        assert_eq!(
            preference(client, "futureSidebar"),
            json!("private-sidebar")
        );
    }
    let writes = dav.writes();
    let unchanged = dav.object.lock().unwrap().unchanged;
    a.service.external_sync_now().await.unwrap();
    assert!(dav.object.lock().unwrap().unchanged > unchanged);
    assert_eq!(dav.writes(), writes);

    b.data.edit("committed-before-disconnect");
    dav.object.lock().unwrap().lose_response = true;
    let _ = b.service.external_sync_now().await;
    let committed = (writes.0 + 1, writes.1 + 1);
    assert_eq!(dav.writes(), committed);
    let status = b.service.external_sync_now().await.unwrap();
    assert!(status.review.is_none() && status.error.is_none());
    assert_eq!(dav.writes(), committed);
    a.service.external_sync_now().await.unwrap();
    assert_eq!(
        preference(&a, "futureLayout"),
        json!("committed-before-disconnect")
    );
    assert_eq!(dav.writes(), committed);
}

#[tokio::test]
async fn later_identical_edit_keeps_its_time_for_a_third_offline_peer() {
    let server = Server::start().await;
    let dav = Dav::start().await;
    let early = Fixture::new(&server).await;
    let late = Fixture::with_device(&server, false, Some(PEER)).await;
    let offline =
        Fixture::with_device(&server, false, Some("33333333-3333-4333-8333-333333333333")).await;
    dav.join(&early).await;
    for peer in [&late, &offline] {
        let ticket = dav.join(peer).await.review.unwrap();
        peer.service
            .external_resolve(ticket, ExternalChoice::Remote)
            .await
            .unwrap();
    }
    assert_eq!(dav.writes(), (1, 1));
    for (peer, text, ms) in [
        (&early, "same-layout", 10_000),
        (&offline, "older-offline-layout", 20_000),
        (&late, "same-layout", 30_000),
    ] {
        peer.data.edit(text);
        let generation = peer.data.generation().unwrap();
        *peer.data.commit_time.lock().unwrap() = Some((generation, ms));
    }
    early.service.external_sync_now().await.unwrap();
    assert_eq!(dav.writes(), (2, 2));
    late.service.external_sync_now().await.unwrap();
    assert_eq!(
        dav.writes(),
        (3, 3),
        "the newer stamp alone must advance the head"
    );
    let status = offline.service.external_sync_now().await.unwrap();
    assert!(status.review.is_none() && status.error.is_none());
    assert_eq!(preference(&offline, "futureLayout"), json!("same-layout"));
    for peer in [&early, &offline, &late] {
        peer.service.external_sync_now().await.unwrap();
    }
    assert_eq!(dav.writes(), (3, 3), "matching clocks must not ping-pong");
}

#[tokio::test]
async fn paused_target_survives_restart_and_disconnect_preserves_remote_bytes() {
    let server = Server::start().await;
    let dav = Dav::start().await;
    let client = Fixture::new(&server).await;
    dav.join(&client).await;
    let paused = client.service.external_set_enabled(false).await.unwrap();
    assert!(!paused.enabled && paused.locked);
    let reads = dav.object.lock().unwrap().reads;
    client.data.edit("pending-while-paused");
    assert!(client.service.external_sync_now().await.is_err());
    assert!(client
        .service
        .prepare_enable(CONSENT_VERSION.into())
        .await
        .is_err());
    assert_eq!(dav.object.lock().unwrap().reads, reads);
    assert_eq!(dav.writes(), (1, 1));
    client.service.shutdown().await;
    let reopened = client.reopen(&server);
    reopened
        .start(Arc::new(crate::TokioTaskSpawner))
        .await
        .unwrap();
    wait_for_auto_sync(|| reopened.external_status().provider.is_some()).await;
    let status = reopened.external_status();
    assert!(status.locked && !status.remembered && !status.enabled);
    // Publishing status precedes completion of the startup observation. Drain
    // that worker before exercising the nonblocking manual command path.
    reopened.shutdown().await;
    assert_eq!(dav.object.lock().unwrap().reads, reads);
    let reopened = client.reopen(&server);
    let resumed = reopened.external_set_enabled(true).await.unwrap();
    assert!(resumed.enabled && resumed.locked);
    reopened.shutdown().await;

    // Enabling persists independently of unlocking when the password isn't remembered.
    let reopened = client.reopen(&server);
    assert_eq!(
        reopened.external_sync_now().await.unwrap_err().message,
        "unlock_required"
    );
    let status = reopened.external_status();
    assert!(status.locked && !status.remembered && status.enabled);
    assert_eq!(dav.object.lock().unwrap().reads, reads);
    assert!(
        !reopened
            .external_unlock(PASSWORD.into(), false)
            .await
            .unwrap()
            .locked
    );
    reopened.external_sync_now().await.unwrap();
    let bytes = dav.object.lock().unwrap().bytes.clone();
    let writes = dav.writes();
    assert!(reopened
        .external_disconnect()
        .await
        .unwrap()
        .provider
        .is_none());
    assert_eq!(dav.writes(), writes);
    assert_eq!(dav.object.lock().unwrap().bytes, bytes);
    reopened.shutdown().await;
}

#[tokio::test]
async fn enabled_official_sync_blocks_external_configuration_before_network_access() {
    let server = Server::start().await;
    let dav = Dav::start().await;
    let client = Fixture::new(&server).await;
    client.prepare().await;
    client.create(false).await.unwrap();
    assert!(client
        .service
        .external_configure(dav.config.clone(), PASSWORD.into(), false, true)
        .await
        .is_err());
    assert_eq!(dav.object.lock().unwrap().reads, 0);
    assert_eq!(dav.writes(), (0, 0));
    assert!(client.service.external_status().provider.is_none());
}

#[tokio::test]
async fn first_join_requires_every_choice_and_can_keep_different_sides() {
    let server = Server::start().await;
    let dav = Dav::start().await;
    let a = Fixture::new(&server).await;
    let b = Fixture::with_device(&server, false, Some(PEER)).await;
    assert_ne!(a.data.device().id, b.data.device().id);
    add_preference(&a);
    add_preference(&b);
    a.data.edit("a-layout");
    b.data.edit("b-layout");
    b.data
        .documents
        .lock()
        .unwrap()
        .documents
        .last_mut()
        .unwrap()
        .value = json!("b-sidebar");
    dav.join(&a).await;
    let review = dav.join(&b).await;
    let token = review.review.unwrap();
    assert_eq!(review.conflicts.len(), 2);
    let public = serde_json::to_string(&review.conflicts).unwrap();
    for private in [
        "futureLayout",
        "futureSidebar",
        "b-layout",
        "private-sidebar",
    ] {
        assert!(!public.contains(private));
    }
    let mut choices = std::collections::BTreeMap::new();
    for (index, conflict) in review.conflicts.iter().enumerate() {
        choices.insert(
            conflict.id.clone(),
            if index == 0 {
                ExternalChoice::Local
            } else {
                ExternalChoice::Remote
            },
        );
    }
    let mut partial = choices.clone();
    partial.pop_first();
    assert!(b
        .service
        .external_resolve_items(token.clone(), partial)
        .await
        .is_err());
    assert_eq!(dav.writes(), (1, 1));
    b.service
        .external_resolve_items(token, choices)
        .await
        .unwrap();
    a.service.external_sync_now().await.unwrap();
    for client in [&a, &b] {
        let layout = preference(client, "futureLayout");
        let sidebar = preference(client, "futureSidebar");
        assert!(
            (layout == json!("b-layout") && sidebar == json!("private-sidebar"))
                || (layout == json!("a-layout") && sidebar == json!("b-sidebar"))
        );
    }
    assert_eq!(
        preference(&a, "futureLayout"),
        preference(&b, "futureLayout")
    );
    assert_eq!(
        preference(&a, "futureSidebar"),
        preference(&b, "futureSidebar")
    );
}

#[tokio::test]
async fn mobile_sync_keeps_desktop_settings_and_applies_shared_channels_in_both_directions() {
    let server = Server::start().await;
    let dav = Dav::start().await;
    let desktop = Fixture::new(&server).await;
    let phone = Fixture::with_device(&server, true, Some(PEER)).await;
    desktop.data.edit("desktop-only");
    phone.data.edit("phone-only");
    dav.join(&desktop).await;
    let ticket = dav.join(&phone).await.review.unwrap();
    phone
        .service
        .external_resolve(ticket, ExternalChoice::Remote)
        .await
        .unwrap();
    let set_channel = |client: &Fixture, name: &str| {
        client
            .data
            .documents
            .lock()
            .unwrap()
            .documents
            .iter_mut()
            .find(|doc| doc.kind == DocumentKind::Channels)
            .unwrap()
            .value["name"] = json!(name);
        client.data.generation.fetch_add(1, Ordering::AcqRel);
    };
    let channel = |client: &Fixture| {
        client
            .data
            .documents
            .lock()
            .unwrap()
            .documents
            .iter()
            .find(|doc| doc.kind == DocumentKind::Channels)
            .unwrap()
            .value["name"]
            .clone()
    };
    set_channel(&phone, "Edited on phone");
    phone.service.external_sync_now().await.unwrap();
    desktop.service.external_sync_now().await.unwrap();
    assert_eq!(channel(&desktop), json!("Edited on phone"));
    set_channel(&desktop, "Edited on desktop");
    desktop.service.external_sync_now().await.unwrap();
    phone.service.external_sync_now().await.unwrap();
    assert_eq!(channel(&phone), json!("Edited on desktop"));
    assert_eq!(preference(&desktop, "futureLayout"), json!("desktop-only"));
    assert_eq!(preference(&phone, "futureLayout"), json!("phone-only"));
}

#[tokio::test]
async fn remembered_key_recovers_after_restart_and_rejects_an_older_authenticated_head() {
    let server = Server::start().await;
    let dav = Dav::start().await;
    let a = Fixture::new(&server).await;
    a.service
        .external_configure(dav.config.clone(), PASSWORD.into(), true, true)
        .await
        .unwrap();
    let old = dav.object.lock().unwrap().bytes.clone();
    a.service.shutdown().await;
    let b = Fixture::with_device(&server, false, Some(PEER)).await;
    let ticket = dav.join(&b).await.review.unwrap();
    b.service
        .external_resolve(ticket, ExternalChoice::Remote)
        .await
        .unwrap();
    b.data.edit("peer-after-restart");
    b.service.external_sync_now().await.unwrap();
    let reopened = a.reopen(&server);
    reopened
        .start(Arc::new(crate::TokioTaskSpawner))
        .await
        .unwrap();
    wait_for_auto_sync(|| reopened.external_status().revision == Some("2".into())).await;
    assert_eq!(preference(&a, "futureLayout"), json!("peer-after-restart"));
    {
        let mut object = dav.object.lock().unwrap();
        object.bytes = old;
        object.commits += 1;
    }
    let writes = dav.writes();
    assert_eq!(
        reopened.external_sync_now().await.unwrap_err().message,
        "revision_conflict"
    );
    assert_eq!(dav.writes(), writes);
    assert_eq!(preference(&a, "futureLayout"), json!("peer-after-restart"));
    reopened.shutdown().await;
}

/// Run each isolated service independently so a failure cannot mask the others.
mod independent_storage_interoperability {
    use super::*;

    #[tokio::test]
    #[ignore = "needs an isolated Apache DAV server"]
    async fn webdav() {
        run(
            ExternalSyncProvider::WebDav,
            "OL_DAV_HOST",
            "tester".into(),
            "OL_DAV_PASSWORD",
        )
        .await;
    }

    #[tokio::test]
    #[ignore = "needs an isolated S3 server"]
    async fn s3() {
        run(
            ExternalSyncProvider::S3,
            "OL_S3_HOST",
            var("MINIO_ROOT_USER"),
            "MINIO_ROOT_PASSWORD",
        )
        .await;
    }

    #[tokio::test]
    #[ignore = "needs an isolated Azure Blob server"]
    async fn azure() {
        run(
            ExternalSyncProvider::Azure,
            "OL_AZURE_HOST",
            String::new(),
            "OL_AZURE_SIGNATURE",
        )
        .await;
    }

    fn var(name: &str) -> String {
        std::env::var(name).expect("cloud test environment required")
    }

    async fn run(provider: ExternalSyncProvider, url: &str, username: String, credential: &str) {
        let endpoint = var(url);
        let secret = var(credential);
        let server = Server::start().await;
        let config = ExternalSyncConfig {
            provider,
            endpoint,
            username,
            secret,
            region: "us-east-1".into(),
            branch: String::new(),
            session_token: String::new(),
        };
        let inspect = object_store::open_loopback(&config).unwrap();
        assert!(
            matches!(inspect.read(None).await, Ok(objects::Read::Missing)),
            "{provider:?}: missing proof"
        );
        let a = Fixture::new(&server).await;
        let b = Fixture::with_device(&server, false, Some(PEER)).await;
        a.data.edit("first-private-value");
        a.service
            .external_configure(config.clone(), PASSWORD.into(), false, true)
            .await
            .unwrap();
        let objects::Read::Found { version, bytes } = inspect.read(None).await.unwrap() else {
            panic!("missing object")
        };
        assert!(!String::from_utf8_lossy(&bytes).contains("first-private-value"));
        assert!(matches!(
            inspect.read(Some(&version)).await,
            Ok(objects::Read::Unchanged)
        ));
        assert_eq!(
            inspect.write(None, b"duplicate create", &|| true).await,
            Err(objects::StoreError::Conflict)
        );
        let joined = b
            .service
            .external_configure(config, PASSWORD.into(), false, true)
            .await
            .unwrap();
        b.service
            .external_resolve(joined.review.unwrap(), ExternalChoice::Remote)
            .await
            .unwrap();
        assert_eq!(preference(&b, "futureLayout"), json!("first-private-value"));
        b.data.edit("peer-revision");
        b.service.external_sync_now().await.unwrap();
        assert_eq!(
            inspect.write(Some(&version), &bytes, &|| true).await,
            Err(objects::StoreError::Conflict)
        );
        a.service.external_sync_now().await.unwrap();
        assert_eq!(preference(&a, "futureLayout"), json!("peer-revision"));
        println!("PASS portable {provider:?}: authenticated create, unchanged, stale write, peer restore");
    }
}
