use super::*;
use openless_credentials_contract::*;
use openless_history_contract::{HistoryQuery, HistoryStore, RecordSource};
use openless_knowledge_contract::{KnowledgeStore, StyleExchange};
use openless_marketplace_contract::{ListingId, Marketplace, MarketplaceError};
use openless_providers_contract::{ChannelStore, ChannelTarget};
use serde_json::json;
use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

type Slots = HashMap<(String, String), Box<[u8]>>;

#[derive(Default)]
struct Items {
    interrupt: AtomicBool,
    data: Mutex<Slots>,
}
impl SecureItems for Items {
    fn read(&self, key: ItemKey) -> VaultResult<'_, ProtectedValue> {
        Box::pin(async move {
            self.data
                .lock()
                .unwrap()
                .get(&(key.namespace, key.account))
                .cloned()
                .map(ProtectedValue)
                .ok_or(CredentialError::Missing)
        })
    }
    fn write(&self, key: ItemKey, value: ProtectedValue) -> VaultResult<'_, ()> {
        Box::pin(async move {
            if key.account.starts_with("provider.") && self.interrupt.swap(false, Ordering::AcqRel)
            {
                return Err(CredentialError::Locked);
            }
            self.data
                .lock()
                .unwrap()
                .insert((key.namespace, key.account), value.0);
            Ok(())
        })
    }
    fn remove(&self, key: ItemKey) -> VaultResult<'_, ()> {
        Box::pin(async move {
            self.data
                .lock()
                .unwrap()
                .remove(&(key.namespace, key.account));
            Ok(())
        })
    }
}

struct Download(Vec<u8>);
const LISTING: &str = "9900b89d-b281-4cc8-a785-14008beb2a27";
impl market::Http for Download {
    fn send(
        &self,
        request: reqwest::Request,
        _: usize,
    ) -> BoxFuture<'_, std::result::Result<market::Response, MarketplaceError>> {
        Box::pin(async move {
            assert_eq!(request.method(), reqwest::Method::GET);
            assert_eq!(
                request.url().as_str(),
                format!("https://market.example.org/v1/packs/{LISTING}/download")
            );
            assert!(!request.headers().contains_key("authorization"));
            Ok(market::Response {
                status: 200,
                retry_after: None,
                bytes: self.0.clone(),
            })
        })
    }
}

#[tokio::test]
async fn official_profile_resumes_after_locked_vault_and_roundtrips_marketplace() {
    let home = tempfile::tempdir().unwrap();
    let data = home.path().join("profile");
    let legacy = home.path().join("OpenLess");
    std::fs::create_dir(&legacy).unwrap();
    let source = legacy.join("openless.sqlite3");
    let db = rusqlite::Connection::open(&source).unwrap();
    db.execute_batch(
        "PRAGMA user_version=3;
        CREATE TABLE store_document(name TEXT PRIMARY KEY,payload TEXT);
        CREATE TABLE history_session(id TEXT PRIMARY KEY,seq INTEGER,payload TEXT);
        CREATE TABLE dictionary_entry(id TEXT PRIMARY KEY,seq INTEGER,payload TEXT);
        CREATE TABLE correction_rule(id TEXT PRIMARY KEY,seq INTEGER,payload TEXT);
        CREATE TABLE style_pack(id TEXT PRIMARY KEY,seq INTEGER,payload TEXT);",
    )
    .unwrap();
    db.execute("INSERT INTO store_document VALUES('preferences.json',?)",[json!({"language":"ja","themeMode":"dark","autoUpdateCheck":false,"activeAsrProvider":"local","activeStylePackId":"custom","marketplaceBaseUrl":"https://market.example.org/v1/"}).to_string()]).unwrap();
    for (table, row) in [
        (
            "history_session",
            json!({"id":"a","createdAt":"2026-12-15T08:00:00Z","finalText":"Entry","rawTranscript":"spoken","durationMs":1000}),
        ),
        (
            "history_session",
            json!({"id":"b","createdAt":"2026-12-15T08:10:00Z","source":"quick_note","finalText":"Note","rawTranscript":"thought","durationMs":2200}),
        ),
        (
            "dictionary_entry",
            json!({"id":"v","phrase":"Quince","enabled":true}),
        ),
        (
            "correction_rule",
            json!({"id":"c","pattern":"Queen","replacement":"Quince","enabled":true}),
        ),
        (
            "style_pack",
            json!({"id":"custom","name":"Letter","description":"Plain text","prompt":"Use short sentences.","active":true,"examples":[]}),
        ),
    ] {
        db.execute(
            &format!("INSERT INTO {table} VALUES(?,1,?)"),
            [row["id"].as_str().unwrap(), &row.to_string()],
        )
        .unwrap();
    }
    drop(db);
    let before = std::fs::read(&source).unwrap();
    let identity = "com.openless.sample";
    let items = Arc::new(Items::default());
    items.interrupt.store(true, Ordering::Release);
    let envelope = json!({"version":2,"active":{"asr":"local"},"providers":{"asr":{"local":{"displayName":"Synthetic","providerType":"openai","order":0,"apiKey":"fixture-only","baseURL":"https://example.invalid","model":"sample"}}}});
    let key = ItemKey {
        namespace: identity.into(),
        account: "credentials.v2".into(),
    };
    items
        .write(
            key.clone(),
            ProtectedValue(envelope.to_string().into_bytes().into()),
        )
        .await
        .unwrap();
    let profile = Profile {
        data,
        legacy,
        legacy_credentials: None,
        cache: home.path().join("cache"),
        identity: identity.into(),
        isolated: true,
    };
    let open = || {
        let vault = Arc::new(Vault::new(identity, items.clone()));
        (
            storage(&profile, items.clone(), vault.clone()).unwrap(),
            vault,
        )
    };
    let (interrupted, _) = open();
    assert_eq!(
        interrupted.migrate().await,
        Err(MigrationError::CredentialStoreLocked)
    );
    assert!(PreferenceStore::load(&*interrupted).await.is_err());
    drop(interrupted);
    for first in [true, false] {
        let (store, vault) = open();
        let report = store.migrate().await.unwrap();
        assert_eq!(report == MigrationReport::AlreadyComplete, !first);
        let mut prefs = PreferenceStore::load(&*store).await.unwrap().unwrap();
        assert_eq!(prefs.settings.language.0, if first { "ja" } else { "de" });
        if first {
            prefs.settings.language = LanguageTag("de".into());
            PreferenceStore::save(&*store, Some(prefs.revision), prefs.settings)
                .await
                .unwrap();
        }
        let channels = ChannelStore::load(&*store).await.unwrap();
        assert_eq!(channels.channels.len(), 1);
        let ChannelTarget::Cloud(cloud) = &channels.channels[0].target else {
            panic!()
        };
        assert!(
            vault
                .resolve(cloud.credential.clone().unwrap())
                .await
                .unwrap()
                .0
                .as_ref()
                == b"fixture-only"
        );
        let library = KnowledgeStore::load(&*store).await.unwrap();
        assert_eq!(library.vocabulary[0].term, "Quince");
        assert_eq!(library.corrections[0].replacement, "Quince");
        let style = &library.styles[0];
        assert_eq!(library.active_style, Some(style.id));
        let records = store
            .search(HistoryQuery {
                source: None,
                text: None,
                time: None,
                channel: None,
                page: PageRequest {
                    after: None,
                    limit: 10.try_into().unwrap(),
                },
            })
            .await
            .unwrap();
        assert_eq!(records.items.len(), 2);
        assert!(
            records
                .items
                .iter()
                .any(|r| r.final_text == "Note" && r.source == RecordSource::QuickNote)
        );
        assert!(
            records
                .items
                .iter()
                .any(|r| r.original_text == "spoken" && r.final_text == "Entry")
        );
        let archive = StyleArchive
            .encode_pack(&style.document, &style.metadata)
            .unwrap();
        let client = market::Client::new(
            Arc::new(Download(archive)),
            vault.clone(),
            vault.reference(SecretPurpose::Marketplace),
            Arc::new(StyleArchive),
        )
        .unwrap()
        .with_marketplace_base_url(move || store.marketplace_base_url(), None);
        let imported = client
            .download(ListingId(LISTING.into()), None)
            .await
            .unwrap();
        assert_eq!(imported.document.instruction, "Use short sentences.");
        assert_eq!(imported.metadata.origin_pack_id.as_deref(), Some(LISTING));
    }
    assert_eq!(std::fs::read(source).unwrap(), before);
    assert!(items.read(key).await.unwrap().0.as_ref() == envelope.to_string().as_bytes());
}

#[test]
fn isolated_host_launches_and_drains() {
    // The child owns its environment. Other tests cannot observe a changed home.
    if std::env::var_os("OPENLESS_OWNED_TEST_CHILD").is_none() {
        let home = tempfile::tempdir().unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .env("OPENLESS_PROFILE", home.path())
            .env("OPENLESS_OWNED_TEST_CHILD", "1")
            .args([
                "--exact",
                "tests::isolated_host_launches_and_drains",
                "--nocapture",
            ])
            .status()
            .unwrap();
        assert!(result.success());
        return;
    }
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
        .block_on(check_startup());
}
async fn check_startup() {
    use futures::StreamExt;
    use openless_desktop_ui_kit::Client;
    let profile = Profile::resolve().unwrap();
    assert!(profile.isolated);
    assert!(profile.legacy_credentials.is_none());
    let instance = Arc::new(os::Instance::under(&profile.data));
    let intent = CliIntent::ShowMain;
    assert_eq!(
        instance.claim_or_forward(intent).await.unwrap(),
        InstanceRole::Primary
    );
    let shell = Arc::new(os::Shell::new());
    let mut requests = shell.events().unwrap();
    let mut launched = tokio::spawn(launch(
        profile,
        instance,
        shell,
        intent,
        Arc::new(Items::default()),
    ));
    let mut guide = false;
    let connected = loop {
        tokio::select! {
            Some(request)=requests.next()=>{
                guide|=matches!(request.effect,os::UiEffect::Window(Window::Onboarding,WindowAction::Show));
                request.finish(Ok(()));
            }
            outcome=&mut launched=>break outcome.unwrap().unwrap()
        }
    };
    assert!(guide);
    let client = Client::new(connected.core);
    let binding = client.bind(|| SnapshotRequest::Lifecycle).await.unwrap();
    assert!(matches!(
        binding.snapshot().projection,
        Projection::Lifecycle(
            LifecycleState::AwaitingPermissions(_) | LifecycleState::Running { .. }
        )
    ));
    let operation = client
        .dispatch(
            RequestId(99),
            Command::Lifecycle(LifecycleCommand::Dispatch(CliIntent::Quit)),
        )
        .await
        .unwrap();
    assert!(matches!(
        operation.result.await,
        Ok(OperationOutput::Completed)
    ));
}

mod live;

#[tokio::test]
async fn hotkey_diagnostics_retry_the_listener_without_crossing_profile_isolation() {
    use openless_lifecycle_contract::Diagnostics as _;
    let document = Arc::new(os::Document::new(host::Editor));
    let permitted = Arc::new(AtomicBool::new(false));
    let access = permitted.clone();
    let diagnostics = Diagnostics::new(false, document.clone())
        .with_hotkey_retry(move || access.load(Ordering::SeqCst));
    assert_eq!(
        diagnostics.diagnose(Diagnostic::RetryHotkeys).await,
        Err(PlatformError::Unavailable)
    );
    permitted.store(true, Ordering::SeqCst);
    assert_eq!(
        diagnostics.diagnose(Diagnostic::RetryHotkeys).await,
        Ok(DiagnosticResult::HotkeysReady)
    );
    let isolated = Diagnostics::new(true, document)
        .with_hotkey_retry(|| panic!("isolated profile cannot install a native tap"));
    assert_eq!(
        isolated.diagnose(Diagnostic::RetryHotkeys).await,
        Err(PlatformError::Unavailable)
    );
}
