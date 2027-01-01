use super::*;
use dbus::arg::PropMap;
use dbus::blocking::stdintf::org_freedesktop_dbus::RequestNameReply;
use dbus::channel::{MatchingReceiver, Sender};
use dbus::message::MatchRule;
use dbus::strings::ErrorName;
use std::collections::HashSet;
use std::ffi::CString;
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc, Arc, Mutex,
};

fn run_in_private_bus(child_test: &str, env_value: &str) {
    let output = std::process::Command::new("dbus-run-session")
        .arg("--")
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", child_test, "--nocapture"])
        .env("OPENLESS_PASSIVE_SECRET_TEST", env_value)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "private bus child {child_test} failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

fn dbus_error(message: &Message, name: &str, text: &str) -> Message {
    message.error(&ErrorName::new(name).unwrap(), &CString::new(text).unwrap())
}

#[derive(Clone)]
struct MockItem {
    path: String,
    label: String,
    attributes: HashMap<String, String>,
    secret: Vec<u8>,
    content_type: String,
    locked: bool,
    unexported: bool,
}

type MethodHook = (&'static str, mpsc::Sender<()>, mpsc::Receiver<()>);

struct MockState {
    default_collection: String,
    collection_locked: bool,
    items: Vec<MockItem>,
    next_id: usize,
    active_sessions: HashMap<String, String>,
    senders: HashSet<String>,
    open_session_calls: usize,
    close_session_calls: usize,
    search_calls: usize,
    create_calls: usize,
    set_secret_calls: usize,
    delete_calls: usize,
    dismiss_calls: usize,
    prompt_calls: usize,
    unlock_calls: usize,
    unexpected_calls: usize,
    total_calls: usize,
    last_create_label: Option<String>,
    last_create_attributes: Option<HashMap<String, String>>,
    last_create_replace: Option<bool>,
    last_content_type: Option<String>,
    omit_get_secrets: bool,
    set_secret_error: Option<&'static str>,
    create_prompt: Option<String>,
    delete_prompt: Option<String>,
    hang_method: Option<&'static str>,
    hook_before_reply: Option<MethodHook>,
}

impl Default for MockState {
    fn default() -> Self {
        Self {
            default_collection: "/org/freedesktop/secrets/collection/test".to_owned(),
            collection_locked: false,
            items: Vec::new(),
            next_id: 1,
            active_sessions: HashMap::new(),
            senders: HashSet::new(),
            open_session_calls: 0,
            close_session_calls: 0,
            search_calls: 0,
            create_calls: 0,
            set_secret_calls: 0,
            delete_calls: 0,
            dismiss_calls: 0,
            prompt_calls: 0,
            unlock_calls: 0,
            unexpected_calls: 0,
            total_calls: 0,
            last_create_label: None,
            last_create_attributes: None,
            last_create_replace: None,
            last_content_type: None,
            omit_get_secrets: false,
            set_secret_error: None,
            create_prompt: None,
            delete_prompt: None,
            hang_method: None,
            hook_before_reply: None,
        }
    }
}

impl MockState {
    fn seed_item(
        &mut self,
        path: &str,
        label: &str,
        attributes: HashMap<String, String>,
        secret: &[u8],
        locked: bool,
    ) {
        self.items.push(MockItem {
            path: path.to_owned(),
            label: label.to_owned(),
            attributes,
            secret: secret.to_vec(),
            content_type: SECRET_CONTENT_TYPE.to_owned(),
            locked,
            unexported: false,
        });
    }
}

struct MockWallet {
    state: Arc<Mutex<MockState>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl MockWallet {
    fn start() -> Self {
        let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap();
        Self::start_at(&address)
    }

    fn start_at(address: &str) -> Self {
        let address = address.to_owned();
        let state = Arc::new(Mutex::new(MockState::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::channel();
        let st = state.clone();
        let done = stop.clone();

        let thread = std::thread::spawn(move || {
            let connection = Connection::new_address(&address).unwrap();
            assert_eq!(
                connection.request_name(SERVICE, true, true, false).unwrap(),
                RequestNameReply::PrimaryOwner
            );
            connection.start_receive(
                MatchRule::new_method_call(),
                Box::new(move |message, conn| handle_wallet_message(&st, &message, conn)),
            );
            ready_tx.send(()).unwrap();
            while !done.load(Ordering::SeqCst) {
                if connection.process(Duration::from_millis(5)).is_err() {
                    break;
                }
            }
        });
        ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        Self {
            state,
            stop,
            thread: Some(thread),
        }
    }

    fn stop(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for MockWallet {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

fn handle_wallet_message(
    state_lock: &Arc<Mutex<MockState>>,
    message: &Message,
    connection: &Connection,
) -> bool {
    let Some(member) = message.member() else {
        return false;
    };
    let method = member.to_string();
    let path = message.path().map(|p| p.to_string()).unwrap_or_default();
    let sender = message.sender().map(|s| s.to_string()).unwrap_or_default();

    let (hang, hook) = {
        let mut state = state_lock.lock().unwrap();
        state.total_calls += 1;
        state.senders.insert(sender.clone());
        match method.as_str() {
            "SearchItems" => state.search_calls += 1,
            "OpenSession" => state.open_session_calls += 1,
            "Close" => state.close_session_calls += 1,
            "CreateItem" => state.create_calls += 1,
            "SetSecret" => state.set_secret_calls += 1,
            "Delete" => state.delete_calls += 1,
            "Dismiss" => state.dismiss_calls += 1,
            "Prompt" => state.prompt_calls += 1,
            "Unlock" => state.unlock_calls += 1,
            _ => {}
        }
        let hang = state.hang_method == Some(method.as_str());
        let hook = if state
            .hook_before_reply
            .as_ref()
            .is_some_and(|(target, _, _)| *target == method.as_str())
        {
            state.hook_before_reply.take()
        } else {
            None
        };
        (hang, hook)
    };

    if hang {
        return true;
    }

    if let Some((_, trigger, resume)) = hook {
        let _ = trigger.send(());
        let _ = resume.recv_timeout(Duration::from_secs(5));
    }

    let reply = {
        let mut state = state_lock.lock().unwrap();
        match method.as_str() {
            "ReadAlias" => {
                let alias: String = message.read1().unwrap();
                let target = if alias == "default" {
                    state.default_collection.as_str()
                } else {
                    "/"
                };
                message.method_return().append1(Path::new(target).unwrap())
            }
            "Get" => {
                let (iface, prop): (String, String) = message.read2().unwrap();
                if iface == COLLECTION_INTERFACE && prop == "Locked" {
                    message
                        .method_return()
                        .append1(Variant(state.collection_locked))
                } else if iface == ITEM_INTERFACE && prop == "Locked" {
                    match state
                        .items
                        .iter()
                        .find(|item| item.path == path && !item.unexported)
                    {
                        Some(item) => message.method_return().append1(Variant(item.locked)),
                        None => dbus_error(message, ERR_UNKNOWN_OBJECT, "unknown item"),
                    }
                } else {
                    state.unexpected_calls += 1;
                    dbus_error(
                        message,
                        "org.freedesktop.DBus.Error.UnknownProperty",
                        "unknown",
                    )
                }
            }
            "SearchItems" => {
                let query: HashMap<String, String> = message.read1().unwrap();
                let mut unlocked = Vec::new();
                let mut locked = Vec::new();
                for item in &state.items {
                    let matches = query
                        .iter()
                        .all(|(key, value)| item.attributes.get(key) == Some(value));
                    if matches {
                        let item_path = Path::new(item.path.clone()).unwrap();
                        if state.collection_locked || item.locked {
                            locked.push(item_path);
                        } else {
                            unlocked.push(item_path);
                        }
                    }
                }
                message.method_return().append2(unlocked, locked)
            }
            "OpenSession" => {
                let id = state.next_id;
                state.next_id += 1;
                let session_path = format!("/org/freedesktop/secrets/session/s{id}");
                state.active_sessions.insert(session_path.clone(), sender);
                message
                    .method_return()
                    .append2(Variant(""), Path::new(session_path).unwrap())
            }
            "Close" => {
                state.active_sessions.remove(&path);
                message.method_return()
            }
            "GetSecrets" => {
                let (paths, session): (Vec<Path<'static>>, Path<'static>) =
                    message.read2().unwrap();
                if !state.active_sessions.contains_key(&*session) {
                    dbus_error(message, ERR_NO_SESSION, "no session")
                } else if state.omit_get_secrets {
                    message.method_return().append1(SecretMap::new())
                } else {
                    let mut out = SecretMap::new();
                    for wanted in paths {
                        if let Some(item) = state.items.iter().find(|item| {
                            item.path.as_str() == &*wanted
                                && !item.unexported
                                && !item.locked
                                && !state.collection_locked
                        }) {
                            out.insert(
                                wanted,
                                (
                                    session.clone(),
                                    Vec::new(),
                                    item.secret.clone(),
                                    item.content_type.clone(),
                                ),
                            );
                        }
                    }
                    message.method_return().append1(out)
                }
            }
            "CreateItem" => {
                let (props, (session, params, value, content_type), replace): (
                    PropMap,
                    SecretTuple,
                    bool,
                ) = message.read3().unwrap();
                assert!(params.is_empty(), "plain session parameters must be empty");
                let label = props
                    .get(ITEM_LABEL_PROPERTY)
                    .and_then(|v| v.0.as_str())
                    .unwrap()
                    .to_owned();
                let mut attributes = HashMap::new();
                let mut iter = props
                    .get(ITEM_ATTRIBUTES_PROPERTY)
                    .and_then(|v| v.0.as_iter())
                    .unwrap();
                while let (Some(key), Some(val)) = (iter.next(), iter.next()) {
                    attributes.insert(
                        key.as_str().unwrap().to_owned(),
                        val.as_str().unwrap().to_owned(),
                    );
                }
                state.last_create_label = Some(label.clone());
                state.last_create_attributes = Some(attributes.clone());
                state.last_create_replace = Some(replace);
                state.last_content_type = Some(content_type.clone());

                if !state.active_sessions.contains_key(&*session) {
                    dbus_error(message, ERR_NO_SESSION, "no session")
                } else if let Some(prompt) = state.create_prompt.clone() {
                    message
                        .method_return()
                        .append2(Path::new("/").unwrap(), Path::new(prompt).unwrap())
                } else if state.collection_locked {
                    dbus_error(message, ERR_IS_LOCKED, "collection locked")
                } else {
                    let existing_idx = if replace {
                        state
                            .items
                            .iter()
                            .position(|item| item.attributes == attributes)
                    } else {
                        None
                    };
                    let item_path = if let Some(idx) = existing_idx {
                        state.items[idx].label = label;
                        state.items[idx].secret = value;
                        state.items[idx].content_type = content_type;
                        state.items[idx].path.clone()
                    } else {
                        let id = state.next_id;
                        state.next_id += 1;
                        let item_path = format!("{}/item{id}", state.default_collection);
                        state.items.push(MockItem {
                            path: item_path.clone(),
                            label,
                            attributes,
                            secret: value,
                            content_type,
                            locked: false,
                            unexported: false,
                        });
                        item_path
                    };
                    message
                        .method_return()
                        .append2(Path::new(item_path).unwrap(), Path::new("/").unwrap())
                }
            }
            "SetSecret" => {
                let (session, params, value, content_type): SecretTuple = message.read1().unwrap();
                assert!(params.is_empty(), "plain session parameters must be empty");
                state.last_content_type = Some(content_type.clone());
                if let Some(err) = state.set_secret_error {
                    dbus_error(message, err, "injected error")
                } else if !state.active_sessions.contains_key(&*session) {
                    dbus_error(message, ERR_NO_SESSION, "no session")
                } else if state.collection_locked {
                    dbus_error(message, ERR_IS_LOCKED, "collection locked")
                } else if let Some(item) = state
                    .items
                    .iter_mut()
                    .find(|item| item.path == path && !item.unexported)
                {
                    if item.locked {
                        dbus_error(message, ERR_IS_LOCKED, "item locked")
                    } else {
                        item.secret = value;
                        item.content_type = content_type;
                        message.method_return()
                    }
                } else {
                    dbus_error(message, ERR_UNKNOWN_OBJECT, "unknown item")
                }
            }
            "Delete" => {
                if let Some(prompt) = state.delete_prompt.clone() {
                    message.method_return().append1(Path::new(prompt).unwrap())
                } else if state.collection_locked {
                    dbus_error(message, ERR_IS_LOCKED, "collection locked")
                } else if let Some(idx) = state
                    .items
                    .iter()
                    .position(|item| item.path == path && !item.unexported)
                {
                    if state.items[idx].locked {
                        dbus_error(message, ERR_IS_LOCKED, "item locked")
                    } else {
                        state.items.remove(idx);
                        message.method_return().append1(Path::new("/").unwrap())
                    }
                } else {
                    dbus_error(message, ERR_UNKNOWN_OBJECT, "unknown item")
                }
            }
            "Dismiss" => message.method_return(),
            "Prompt" => dbus_error(
                message,
                "org.freedesktop.DBus.Error.Failed",
                "prompt forbidden",
            ),
            "Unlock" => dbus_error(
                message,
                "org.freedesktop.DBus.Error.Failed",
                "unlock forbidden",
            ),
            _ => {
                state.unexpected_calls += 1;
                dbus_error(
                    message,
                    "org.freedesktop.DBus.Error.UnknownMethod",
                    "unexpected method",
                )
            }
        }
    };
    let _ = connection.send(reply);
    true
}

struct MockInput {
    hang: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl MockInput {
    fn start() -> Self {
        let hang = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::channel();
        let hang_flag = hang.clone();
        let done = stop.clone();

        let thread = std::thread::spawn(move || {
            let connection = Connection::new_session().unwrap();
            assert_eq!(
                connection
                    .request_name(crate::fcitx5::DESTINATION, true, true, false)
                    .unwrap(),
                RequestNameReply::PrimaryOwner
            );
            connection.start_receive(
                MatchRule::new_method_call(),
                Box::new(move |message, conn| {
                    if message.member().as_deref() != Some("Introspect")
                        || message.path().as_deref() != Some(crate::fcitx5::OBJECT_PATH)
                    {
                        return false;
                    }
                    if hang_flag.load(Ordering::SeqCst) {
                        return true;
                    }
                    let xml = "<node><interface name='org.fcitx.Fcitx.OpenLess1'><method name='CaptureFocusedDictationTarget'><arg type='s'/><arg direction='out' type='i'/></method><method name='CommitDictationTarget'><arg type='s'/><arg type='s'/><arg direction='out' type='i'/></method><method name='CancelDictationTarget'/><method name='GetSelectionText'/></interface></node>";
                    let _ = conn.send(message.method_return().append1(xml));
                    true
                }),
            );
            ready_tx.send(()).unwrap();
            while !done.load(Ordering::SeqCst) {
                if connection.process(Duration::from_millis(5)).is_err() {
                    break;
                }
            }
        });
        ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        Self {
            hang,
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for MockInput {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[test]
fn reads_never_request_unlock_on_private_bus() {
    run_in_private_bus("passive_secret::tests::private_bus_child", "1");
}

#[test]
fn private_bus_child() {
    if std::env::var("OPENLESS_PASSIVE_SECRET_TEST").as_deref() != Ok("1") {
        return;
    }
    let mock = Connection::new_session().unwrap();
    mock.request_name("org.freedesktop.secrets", false, true, false)
        .unwrap();
    let phase = Arc::new(AtomicUsize::new(0));
    let unexpected = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let (p, bad) = (phase.clone(), unexpected.clone());
    mock.start_receive(
        MatchRule::new_method_call(),
        Box::new(move |message, connection| {
            let method = message.member().unwrap().to_string();
            let phase = p.load(Ordering::SeqCst);
            let reply = match method.as_str() {
                "ReadAlias" => message
                    .method_return()
                    .append1(Path::new("/org/freedesktop/secrets/collection/test").unwrap()),
                "Get" => message.method_return().append1(Variant(phase == 0)),
                "SearchItems" => {
                    let item = Path::new("/org/freedesktop/secrets/collection/test/item").unwrap();
                    message.method_return().append2(
                        if phase == 1 {
                            vec![]
                        } else {
                            vec![item.clone()]
                        },
                        if phase == 1 { vec![item] } else { vec![] },
                    )
                }
                "OpenSession" => message.method_return().append2(
                    Variant(""),
                    Path::new("/org/freedesktop/secrets/session/test").unwrap(),
                ),
                "GetSecrets" => {
                    let (paths, session): (Vec<Path<'static>>, Path<'static>) =
                        message.read2().unwrap();
                    let secrets = if phase == 3 {
                        HashMap::new()
                    } else {
                        HashMap::from([(
                            paths[0].clone(),
                            (
                                session,
                                Vec::<u8>::new(),
                                b"private-test-value".to_vec(),
                                "text/plain".to_string(),
                            ),
                        )])
                    };
                    message.method_return().append1(secrets)
                }
                "Close" => message.method_return(),
                _ => {
                    bad.fetch_add(1, Ordering::SeqCst);
                    message.method_return()
                }
            };
            connection.send(reply).unwrap();
            true
        }),
    );
    let done = stop.clone();
    let worker = std::thread::spawn(move || {
        while !done.load(Ordering::SeqCst) {
            mock.process(Duration::from_millis(20)).unwrap();
        }
    });
    assert_eq!(
        read("test-service", "test-account").unwrap_err().code,
        BackendErrorCode::VaultLocked,
        "locked collection must fail without prompting"
    );
    phase.store(1, Ordering::SeqCst);
    assert_eq!(
        read("test-service", "test-account").unwrap_err().code,
        BackendErrorCode::VaultLocked,
        "locked item must not be unlocked implicitly"
    );
    phase.store(2, Ordering::SeqCst);
    assert_eq!(
        read("test-service", "test-account")
            .unwrap()
            .unwrap()
            .expose_secret(),
        "private-test-value"
    );
    phase.store(3, Ordering::SeqCst);
    let omitted = read("test-service", "test-account").unwrap_err();
    assert_eq!(
        omitted.code,
        BackendErrorCode::Persistence,
        "GetSecrets omitting an unlocked item must not falsely report VaultLocked"
    );
    assert_eq!(
        unexpected.load(Ordering::SeqCst),
        0,
        "no Unlock, Prompt, create, or write calls are permitted"
    );
    stop.store(true, Ordering::SeqCst);
    worker.join().unwrap();
}

#[test]
fn writes_preserve_keyring_identity_and_close_sessions() {
    run_in_private_bus(
        "passive_secret::tests::write_roundtrip_child",
        "write_roundtrip_child",
    );
}

#[test]
fn write_roundtrip_child() {
    if std::env::var("OPENLESS_PASSIVE_SECRET_TEST").as_deref() != Ok("write_roundtrip_child") {
        return;
    }
    let wallet = MockWallet::start();
    let deadline = || Instant::now() + TIMEOUT;

    // Seed an unrelated user credential to prove empty/blank identities never touch it.
    wallet.state.lock().unwrap().seed_item(
        "/org/freedesktop/secrets/collection/test/unrelated",
        "unrelated-user-secret",
        HashMap::from([
            ("service".to_owned(), "other.app".to_owned()),
            ("username".to_owned(), "alice".to_owned()),
        ]),
        b"keep-me",
        false,
    );

    let dummy = SecretValue::new("never-written");
    for (svc, acct) in [
        ("", "acct"),
        ("   ", "acct"),
        ("svc", ""),
        ("svc", "   "),
        ("svc\0bad", "acct"),
        ("svc", "acct\0bad"),
    ] {
        assert_eq!(
            write(svc, acct, None, deadline()).unwrap_err().code,
            BackendErrorCode::InvalidArgument
        );
        assert_eq!(
            write(svc, acct, Some(&dummy), deadline()).unwrap_err().code,
            BackendErrorCode::InvalidArgument
        );
        assert_eq!(
            read(svc, acct).unwrap_err().code,
            BackendErrorCode::InvalidArgument
        );
    }
    {
        let state = wallet.state.lock().unwrap();
        assert_eq!(
            state.total_calls, 0,
            "invalid identities must fail before contacting D-Bus"
        );
        assert_eq!(state.items.len(), 1);
    }

    // Create a brand new credential with exact keyring 4.2.0 / zbus-secret-service-keyring-store 1.0.1 identity.
    write(
        "com.openless.app",
        "acct-1",
        Some(&SecretValue::new("secret-v1")),
        deadline(),
    )
    .unwrap();
    {
        let state = wallet.state.lock().unwrap();
        assert_eq!(state.create_calls, 1);
        assert_eq!(state.set_secret_calls, 0);
        assert_eq!(
            state.last_create_label.as_deref(),
            Some("keyring:acct-1@com.openless.app")
        );
        assert_eq!(
            state.last_create_attributes.as_ref(),
            Some(&HashMap::from([
                ("service".to_owned(), "com.openless.app".to_owned()),
                ("username".to_owned(), "acct-1".to_owned()),
            ]))
        );
        assert_eq!(state.last_create_replace, Some(false));
        assert_eq!(
            state.last_content_type.as_deref(),
            Some(SECRET_CONTENT_TYPE)
        );
        assert_eq!(state.open_session_calls, state.close_session_calls);
        assert!(state.active_sessions.is_empty());
    }
    assert_eq!(
        read("com.openless.app", "acct-1")
            .unwrap()
            .unwrap()
            .expose_secret(),
        "secret-v1"
    );

    // Seed a pre-existing item with a custom label and provider-added attribute (e.g. xdg:schema).
    wallet.state.lock().unwrap().seed_item(
        "/org/freedesktop/secrets/collection/test/existing_custom",
        "Custom User Label",
        HashMap::from([
            ("service".to_owned(), "com.openless.app".to_owned()),
            ("username".to_owned(), "custom-acct".to_owned()),
            (
                "xdg:schema".to_owned(),
                "org.freedesktop.Secret.Generic".to_owned(),
            ),
        ]),
        b"old-secret",
        false,
    );

    // Updating an existing item must use Item.SetSecret and preserve label + extra attributes + path.
    write(
        "com.openless.app",
        "custom-acct",
        Some(&SecretValue::new("updated-secret")),
        deadline(),
    )
    .unwrap();
    {
        let state = wallet.state.lock().unwrap();
        assert_eq!(state.create_calls, 1, "update must not recreate item");
        assert_eq!(state.set_secret_calls, 1);
        let item = state
            .items
            .iter()
            .find(|i| i.path == "/org/freedesktop/secrets/collection/test/existing_custom")
            .unwrap();
        assert_eq!(item.label, "Custom User Label");
        assert_eq!(
            item.attributes.get("xdg:schema").map(String::as_str),
            Some("org.freedesktop.Secret.Generic")
        );
        assert_eq!(item.secret, b"updated-secret");
        assert_eq!(item.content_type, SECRET_CONTENT_TYPE);
        assert!(state.active_sessions.is_empty());
    }
    assert_eq!(
        read("com.openless.app", "custom-acct")
            .unwrap()
            .unwrap()
            .expose_secret(),
        "updated-secret"
    );

    // Delete existing item and confirm idempotent delete of absent item.
    let sessions_before_delete = wallet.state.lock().unwrap().open_session_calls;
    write("com.openless.app", "acct-1", None, deadline()).unwrap();
    assert!(read("com.openless.app", "acct-1").unwrap().is_none());
    assert_eq!(wallet.state.lock().unwrap().delete_calls, 1);
    assert_eq!(
        wallet.state.lock().unwrap().open_session_calls,
        sessions_before_delete,
        "delete does not need OpenSession"
    );

    write("com.openless.app", "acct-1", None, deadline()).unwrap();
    {
        let state = wallet.state.lock().unwrap();
        assert_eq!(state.delete_calls, 1, "absent delete must not call Delete");
        assert!(
            state.items.iter().any(|i| i.path
                == "/org/freedesktop/secrets/collection/test/unrelated"
                && i.secret == b"keep-me"),
            "unrelated credentials must remain untouched"
        );
        assert_eq!(
            state.senders.len(),
            1,
            "healthy ops reuse one bus connection"
        );
        assert_eq!(state.open_session_calls, state.close_session_calls);
        assert_eq!(state.prompt_calls, 0);
        assert_eq!(state.unlock_calls, 0);
        assert_eq!(state.unexpected_calls, 0);
    }

    wallet.stop();
}

#[test]
fn writes_reject_locked_temporary_ambiguous_and_never_prompt() {
    run_in_private_bus(
        "passive_secret::tests::write_guards_child",
        "write_guards_child",
    );
}

#[test]
fn write_guards_child() {
    if std::env::var("OPENLESS_PASSIVE_SECRET_TEST").as_deref() != Ok("write_guards_child") {
        return;
    }
    let wallet = MockWallet::start();
    let deadline = || Instant::now() + TIMEOUT;
    let secret = SecretValue::new("super-secret-do-not-leak-987654");

    // 1. Locked default collection rejects writes and deletes before SearchItems.
    wallet.state.lock().unwrap().collection_locked = true;
    let err = write("svc", "acct", Some(&secret), deadline()).unwrap_err();
    assert_eq!(err.code, BackendErrorCode::VaultLocked);
    assert!(err.retryable);
    assert!(!err.message.contains(secret.expose_secret()));
    let err = write("svc", "acct", None, deadline()).unwrap_err();
    assert_eq!(err.code, BackendErrorCode::VaultLocked);
    assert_eq!(wallet.state.lock().unwrap().search_calls, 0);
    wallet.state.lock().unwrap().collection_locked = false;

    // 2. Temporary default collection rejects writes and deletes before SearchItems.
    wallet.state.lock().unwrap().default_collection =
        "/org/freedesktop/secrets/collection/session".to_owned();
    let err = write("svc", "acct", Some(&secret), deadline()).unwrap_err();
    assert_eq!(err.code, BackendErrorCode::Persistence);
    assert!(err.message.contains("temporary"));
    assert!(!err.message.contains(secret.expose_secret()));
    let err = write("svc", "acct", None, deadline()).unwrap_err();
    assert_eq!(err.code, BackendErrorCode::Persistence);
    assert!(err.message.contains("temporary"));
    assert_eq!(wallet.state.lock().unwrap().search_calls, 0);
    wallet.state.lock().unwrap().default_collection =
        "/org/freedesktop/secrets/collection/test".to_owned();

    // 3. Locked matching item rejects writes and deletes even if an unlocked duplicate exists.
    {
        let mut state = wallet.state.lock().unwrap();
        state.seed_item(
            "/org/freedesktop/secrets/collection/test/locked_1",
            "locked",
            HashMap::from([
                ("service".to_owned(), "svc".to_owned()),
                ("username".to_owned(), "locked-acct".to_owned()),
            ]),
            b"orig-locked",
            true,
        );
        state.seed_item(
            "/org/freedesktop/secrets/collection/test/unlocked_dup",
            "unlocked",
            HashMap::from([
                ("service".to_owned(), "svc".to_owned()),
                ("username".to_owned(), "locked-acct".to_owned()),
            ]),
            b"orig-unlocked",
            false,
        );
    }
    assert_eq!(
        write("svc", "locked-acct", Some(&secret), deadline())
            .unwrap_err()
            .code,
        BackendErrorCode::VaultLocked
    );
    assert_eq!(
        write("svc", "locked-acct", None, deadline())
            .unwrap_err()
            .code,
        BackendErrorCode::VaultLocked
    );

    // 4. Ambiguous unlocked matches refuse read, write, and delete without altering either item.
    {
        let mut state = wallet.state.lock().unwrap();
        state.seed_item(
            "/org/freedesktop/secrets/collection/test/dup_1",
            "dup1",
            HashMap::from([
                ("service".to_owned(), "svc".to_owned()),
                ("username".to_owned(), "dup-acct".to_owned()),
            ]),
            b"keep-dup-1",
            false,
        );
        state.seed_item(
            "/org/freedesktop/secrets/collection/test/dup_2",
            "dup2",
            HashMap::from([
                ("service".to_owned(), "svc".to_owned()),
                ("username".to_owned(), "dup-acct".to_owned()),
            ]),
            b"keep-dup-2",
            false,
        );
    }
    assert_eq!(
        read("svc", "dup-acct").unwrap_err().code,
        BackendErrorCode::Persistence
    );
    let err = write("svc", "dup-acct", Some(&secret), deadline()).unwrap_err();
    assert_eq!(err.code, BackendErrorCode::Persistence);
    assert!(err.message.contains("Multiple matching"));
    let err = write("svc", "dup-acct", None, deadline()).unwrap_err();
    assert_eq!(err.code, BackendErrorCode::Persistence);
    assert!(err.message.contains("Multiple matching"));
    {
        let state = wallet.state.lock().unwrap();
        assert_eq!(state.create_calls, 0);
        assert_eq!(state.set_secret_calls, 0);
        assert_eq!(state.delete_calls, 0);
        assert_eq!(
            state
                .items
                .iter()
                .filter(|i| i.attributes.get("username").map(String::as_str) == Some("dup-acct"))
                .count(),
            2
        );
    }

    // 5. Temporary matching item (inside /collection/session/) is rejected on read/write/delete.
    wallet.state.lock().unwrap().seed_item(
        "/org/freedesktop/secrets/collection/session/temp_1",
        "temp",
        HashMap::from([
            ("service".to_owned(), "svc".to_owned()),
            ("username".to_owned(), "temp-item-acct".to_owned()),
        ]),
        b"ephemeral",
        false,
    );
    assert!(read("svc", "temp-item-acct")
        .unwrap_err()
        .message
        .contains("temporary"));
    assert!(write("svc", "temp-item-acct", Some(&secret), deadline())
        .unwrap_err()
        .message
        .contains("temporary"));
    assert!(write("svc", "temp-item-acct", None, deadline())
        .unwrap_err()
        .message
        .contains("temporary"));

    // 6. CreateItem returning a prompt path must never call Prompt, must Dismiss, close session, and return VaultLocked.
    wallet.state.lock().unwrap().create_prompt =
        Some("/org/freedesktop/secrets/prompt/create_1".to_owned());
    let err = write("svc", "prompt-create", Some(&secret), deadline()).unwrap_err();
    assert_eq!(err.code, BackendErrorCode::VaultLocked);
    assert!(err.retryable);
    assert!(!err.message.contains(secret.expose_secret()));
    {
        let mut state = wallet.state.lock().unwrap();
        assert_eq!(state.prompt_calls, 0);
        assert_eq!(state.dismiss_calls, 1);
        assert!(state.active_sessions.is_empty());
        state.create_prompt = None;
    }

    // 7. Delete returning a prompt path must never call Prompt, must Dismiss, and return VaultLocked.
    wallet.state.lock().unwrap().seed_item(
        "/org/freedesktop/secrets/collection/test/prompt_del_item",
        "prompt-del",
        HashMap::from([
            ("service".to_owned(), "svc".to_owned()),
            ("username".to_owned(), "prompt-del".to_owned()),
        ]),
        b"still-here",
        false,
    );
    wallet.state.lock().unwrap().delete_prompt =
        Some("/org/freedesktop/secrets/prompt/delete_1".to_owned());
    let err = write("svc", "prompt-del", None, deadline()).unwrap_err();
    assert_eq!(err.code, BackendErrorCode::VaultLocked);
    {
        let mut state = wallet.state.lock().unwrap();
        assert_eq!(state.prompt_calls, 0);
        assert_eq!(state.dismiss_calls, 2);
        assert!(state
            .items
            .iter()
            .any(|i| i.path == "/org/freedesktop/secrets/collection/test/prompt_del_item"));
        state.delete_prompt = None;
    }

    // 8. SetSecret returning IsLocked returns VaultLocked and closes session cleanly.
    wallet.state.lock().unwrap().set_secret_error = Some(ERR_IS_LOCKED);
    let err = write("svc", "prompt-del", Some(&secret), deadline()).unwrap_err();
    assert_eq!(err.code, BackendErrorCode::VaultLocked);
    {
        let mut state = wallet.state.lock().unwrap();
        state.set_secret_error = None;
        assert!(state.active_sessions.is_empty());
        assert_eq!(state.open_session_calls, state.close_session_calls);
        assert_eq!(
            state.senders.len(),
            1,
            "guard errors keep connection healthy"
        );
        assert_eq!(state.prompt_calls, 0);
        assert_eq!(state.unlock_calls, 0);
        assert_eq!(state.unexpected_calls, 0);
    }

    wallet.stop();
}

#[test]
fn writes_reject_owner_handover_before_mutation() {
    run_in_private_bus(
        "passive_secret::tests::write_owner_change_child",
        "write_owner_change_child",
    );
}

#[test]
fn write_owner_change_child() {
    if std::env::var("OPENLESS_PASSIVE_SECRET_TEST").as_deref() != Ok("write_owner_change_child") {
        return;
    }
    let deadline = || Instant::now() + TIMEOUT;

    // Part A: Owner changes from mock_1 to mock_2 during SearchItems (create path).
    let mock_1 = MockWallet::start();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (resume_tx, resume_rx) = mpsc::channel();
    mock_1.state.lock().unwrap().hook_before_reply = Some(("SearchItems", entered_tx, resume_rx));

    let write_handle = std::thread::spawn(move || {
        write(
            "com.openless.app",
            "handover-create",
            Some(&SecretValue::new("aborted-v1")),
            deadline(),
        )
    });
    entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();

    let mock_2 = MockWallet::start();
    resume_tx.send(()).unwrap();
    let err = write_handle.join().unwrap().unwrap_err();
    assert_eq!(err.code, BackendErrorCode::Persistence);
    assert!(err.retryable);
    {
        let s1 = mock_1.state.lock().unwrap();
        assert_eq!(s1.create_calls, 0, "deposed owner must not be mutated");
        assert_eq!(s1.set_secret_calls, 0);
        assert_eq!(s1.delete_calls, 0);
        assert!(s1.active_sessions.is_empty());
    }
    assert_eq!(
        mock_2.state.lock().unwrap().total_calls,
        0,
        "new owner must not receive mid-flight calls from earlier preflight"
    );

    // Part B: Owner changes from mock_2 to mock_3 during OpenSession.
    let (entered_tx, entered_rx) = mpsc::channel();
    let (resume_tx, resume_rx) = mpsc::channel();
    mock_2.state.lock().unwrap().hook_before_reply = Some(("OpenSession", entered_tx, resume_rx));

    let write_handle = std::thread::spawn(move || {
        write(
            "com.openless.app",
            "handover-session",
            Some(&SecretValue::new("aborted-v2")),
            deadline(),
        )
    });
    entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();

    let mock_3 = MockWallet::start();
    resume_tx.send(()).unwrap();
    let err = write_handle.join().unwrap().unwrap_err();
    assert_eq!(err.code, BackendErrorCode::Persistence);
    assert!(err.retryable);
    {
        let s2 = mock_2.state.lock().unwrap();
        assert_eq!(s2.open_session_calls, 1);
        assert_eq!(
            s2.close_session_calls, 1,
            "session opened on deposed owner must be closed before aborting"
        );
        assert_eq!(s2.create_calls, 0);
        assert_eq!(s2.set_secret_calls, 0);
    }
    assert_eq!(mock_3.state.lock().unwrap().total_calls, 0);

    // Part C: Delete aborted on owner handover during SearchItems.
    mock_3.state.lock().unwrap().seed_item(
        "/org/freedesktop/secrets/collection/test/del_handover",
        "del",
        HashMap::from([
            ("service".to_owned(), "com.openless.app".to_owned()),
            ("username".to_owned(), "handover-delete".to_owned()),
        ]),
        b"keep-across-handover",
        false,
    );
    let (entered_tx, entered_rx) = mpsc::channel();
    let (resume_tx, resume_rx) = mpsc::channel();
    mock_3.state.lock().unwrap().hook_before_reply = Some(("SearchItems", entered_tx, resume_rx));

    let del_handle =
        std::thread::spawn(move || write("com.openless.app", "handover-delete", None, deadline()));
    entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();

    let mock_4 = MockWallet::start();
    resume_tx.send(()).unwrap();
    let err = del_handle.join().unwrap().unwrap_err();
    assert_eq!(err.code, BackendErrorCode::Persistence);
    assert!(err.retryable);
    assert_eq!(mock_3.state.lock().unwrap().delete_calls, 0);
    assert_eq!(mock_4.state.lock().unwrap().total_calls, 0);

    // Next write resolves mock_4 cleanly on the reused client connection.
    write(
        "com.openless.app",
        "fresh-key",
        Some(&SecretValue::new("on-mock-4")),
        deadline(),
    )
    .unwrap();
    assert_eq!(
        read("com.openless.app", "fresh-key")
            .unwrap()
            .unwrap()
            .expose_secret(),
        "on-mock-4"
    );
    {
        let s1_senders = mock_1.state.lock().unwrap().senders.clone();
        let s4 = mock_4.state.lock().unwrap();
        assert_eq!(s4.senders.len(), 1);
        let s4_sender = s4.senders.iter().next().unwrap();
        assert!(
            s1_senders.contains(s4_sender),
            "owner handover must reuse the healthy client bus connection"
        );
        assert_eq!(s4.prompt_calls, 0);
        assert_eq!(s4.unlock_calls, 0);
    }

    mock_4.stop();
    mock_3.stop();
    mock_2.stop();
    mock_1.stop();
}

#[test]
fn write_timeout_returns_outcome_unknown_without_retry_or_overwrite() {
    run_in_private_bus(
        "passive_secret::tests::write_timeout_child",
        "write_timeout_child",
    );
}

#[test]
fn write_timeout_child() {
    if std::env::var("OPENLESS_PASSIVE_SECRET_TEST").as_deref() != Ok("write_timeout_child") {
        return;
    }
    let wallet = MockWallet::start();

    // 1. Local expired deadline / BudgetExhausted must NOT disconnect a healthy connection.
    assert!(read("com.openless.app", "absent").unwrap().is_none());
    assert_eq!(wallet.state.lock().unwrap().senders.len(), 1);
    let err = write(
        "com.openless.app",
        "never-sent",
        Some(&SecretValue::new("v0")),
        Instant::now(),
    )
    .unwrap_err();
    assert_eq!(err.code, BackendErrorCode::Persistence);
    assert!(err.retryable);
    let budget_err = run(Instant::now() + TIMEOUT, |access, _| {
        let expired = Access::new(access.connection, Instant::now());
        expired.wallet().map(drop)
    })
    .unwrap_err();
    assert_eq!(budget_err.code, BackendErrorCode::Persistence);
    assert!(budget_err.retryable);
    assert!(read("com.openless.app", "absent").unwrap().is_none());
    assert_eq!(
        wallet.state.lock().unwrap().senders.len(),
        1,
        "local remaining budget exhaustion must not drop a healthy connection"
    );

    // 2. Preflight timeout before request.write returns retryable Persistence and never mutates.
    let (entered_tx, entered_rx) = mpsc::channel();
    let (resume_tx, resume_rx) = mpsc::channel();
    wallet.state.lock().unwrap().hook_before_reply = Some(("SearchItems", entered_tx, resume_rx));
    let preflight_err = write(
        "com.openless.app",
        "preflight-timeout",
        Some(&SecretValue::new("must-not-write")),
        Instant::now() + Duration::from_millis(150),
    )
    .unwrap_err();
    assert_eq!(preflight_err.code, BackendErrorCode::Persistence);
    assert!(preflight_err.retryable);
    entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    resume_tx.send(()).unwrap();
    assert!(read("com.openless.app", "preflight-timeout")
        .unwrap()
        .is_none());
    {
        let state = wallet.state.lock().unwrap();
        assert_eq!(state.create_calls, 0);
        assert_eq!(state.set_secret_calls, 0);
        assert_eq!(state.delete_calls, 0);
    }

    // 3. Mutation timeout after dispatch returns OutcomeUnknown, does not auto-retry,
    // drops the wedged connection, and a subsequent write sees the late write and wins cleanly.
    let senders_before_timeout = wallet.state.lock().unwrap().senders.len();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (resume_tx, resume_rx) = mpsc::channel();
    wallet.state.lock().unwrap().hook_before_reply = Some(("CreateItem", entered_tx, resume_rx));
    let timeout_err = write(
        "com.openless.app",
        "delayed-key",
        Some(&SecretValue::new("first-value")),
        Instant::now() + Duration::from_millis(150),
    )
    .unwrap_err();
    assert_eq!(timeout_err.code, BackendErrorCode::OutcomeUnknown);
    assert!(
        !timeout_err.retryable,
        "OutcomeUnknown must never be marked auto-retryable"
    );
    entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(
        wallet.state.lock().unwrap().create_calls,
        1,
        "timed out write must not auto-retry"
    );

    // Queue the follow-up write while the delayed write is still blocked inside the mock wallet.
    let second_write = std::thread::spawn(|| {
        write(
            "com.openless.app",
            "delayed-key",
            Some(&SecretValue::new("second-value")),
            Instant::now() + Duration::from_secs(3),
        )
    });
    // Release the delayed first write; it commits on the mock, then the second write runs.
    resume_tx.send(()).unwrap();
    second_write.join().unwrap().unwrap();

    assert_eq!(
        read("com.openless.app", "delayed-key")
            .unwrap()
            .unwrap()
            .expose_secret(),
        "second-value"
    );
    {
        let state = wallet.state.lock().unwrap();
        assert_eq!(
            state.items.len(),
            1,
            "late CreateItem followed by new write must not leave duplicate items"
        );
        assert_eq!(state.create_calls, 1);
        assert_eq!(state.set_secret_calls, 1);
        assert!(
            state.senders.len() > senders_before_timeout,
            "mutation timeout must drop and replace the wedged connection"
        );
    }

    // 4. Delete timeout after dispatch returns OutcomeUnknown without auto-retry.
    let (entered_tx, entered_rx) = mpsc::channel();
    let (resume_tx, resume_rx) = mpsc::channel();
    wallet.state.lock().unwrap().hook_before_reply = Some(("Delete", entered_tx, resume_rx));
    let del_err = write(
        "com.openless.app",
        "delayed-key",
        None,
        Instant::now() + Duration::from_millis(150),
    )
    .unwrap_err();
    assert_eq!(del_err.code, BackendErrorCode::OutcomeUnknown);
    assert!(!del_err.retryable);
    entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(wallet.state.lock().unwrap().delete_calls, 1);
    resume_tx.send(()).unwrap();
    assert!(read("com.openless.app", "delayed-key").unwrap().is_none());
    {
        let state = wallet.state.lock().unwrap();
        assert_eq!(state.prompt_calls, 0);
        assert_eq!(state.unlock_calls, 0);
        assert_eq!(state.unexpected_calls, 0);
    }

    wallet.stop();
}

#[test]
fn read_missing_secret_and_status_probe_fault_isolation() {
    run_in_private_bus(
        "passive_secret::tests::review_fixes_child",
        "review_fixes_child",
    );
}

#[test]
fn review_fixes_child() {
    if std::env::var("OPENLESS_PASSIVE_SECRET_TEST").as_deref() != Ok("review_fixes_child") {
        return;
    }
    let wallet = MockWallet::start();
    let input = MockInput::start();

    // Part A: GetSecrets omitting an item must classify true lock vs deletion vs unlocked failure.
    wallet.state.lock().unwrap().seed_item(
        "/org/freedesktop/secrets/collection/test/item_1",
        "item-1",
        HashMap::from([
            ("service".to_owned(), "svc".to_owned()),
            ("username".to_owned(), "missing-case".to_owned()),
        ]),
        b"val",
        false,
    );
    wallet.state.lock().unwrap().omit_get_secrets = true;

    // A1: Item still reports Locked == false -> Persistence (NOT VaultLocked).
    let err = read("svc", "missing-case").unwrap_err();
    assert_eq!(err.code, BackendErrorCode::Persistence);
    assert!(err.retryable);

    // A2: Item becomes locked between SearchItems and GetSecrets -> VaultLocked.
    let (entered_tx, entered_rx) = mpsc::channel();
    let (resume_tx, resume_rx) = mpsc::channel();
    wallet.state.lock().unwrap().hook_before_reply = Some(("GetSecrets", entered_tx, resume_rx));
    let read_handle = std::thread::spawn(|| read("svc", "missing-case"));
    entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    wallet.state.lock().unwrap().items[0].locked = true;
    resume_tx.send(()).unwrap();
    assert_eq!(
        read_handle.join().unwrap().unwrap_err().code,
        BackendErrorCode::VaultLocked
    );

    // A3: Item is deleted concurrently between SearchItems and GetSecrets -> Ok(None) (NOT VaultLocked).
    wallet.state.lock().unwrap().items[0].locked = false;
    let (entered_tx, entered_rx) = mpsc::channel();
    let (resume_tx, resume_rx) = mpsc::channel();
    wallet.state.lock().unwrap().hook_before_reply = Some(("GetSecrets", entered_tx, resume_rx));
    let read_handle = std::thread::spawn(|| read("svc", "missing-case"));
    entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    wallet.state.lock().unwrap().items.clear();
    resume_tx.send(()).unwrap();
    assert!(read_handle.join().unwrap().unwrap().is_none());

    // A4: Collection locks and unexports item between SearchItems and GetSecrets -> VaultLocked.
    wallet.state.lock().unwrap().seed_item(
        "/org/freedesktop/secrets/collection/test/item_2",
        "item-2",
        HashMap::from([
            ("service".to_owned(), "svc".to_owned()),
            ("username".to_owned(), "missing-case".to_owned()),
        ]),
        b"val2",
        false,
    );
    let (entered_tx, entered_rx) = mpsc::channel();
    let (resume_tx, resume_rx) = mpsc::channel();
    wallet.state.lock().unwrap().hook_before_reply = Some(("GetSecrets", entered_tx, resume_rx));
    let read_handle = std::thread::spawn(|| read("svc", "missing-case"));
    entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    {
        let mut state = wallet.state.lock().unwrap();
        state.collection_locked = true;
        state.items[0].unexported = true;
    }
    resume_tx.send(()).unwrap();
    assert_eq!(
        read_handle.join().unwrap().unwrap_err().code,
        BackendErrorCode::VaultLocked
    );

    // Reset wallet to healthy state for status() isolation checks.
    {
        let mut state = wallet.state.lock().unwrap();
        state.omit_get_secrets = false;
        state.collection_locked = false;
        state.items[0].unexported = false;
    }

    // Part B: status() probes wallet and input independently and does not swallow disconnects.
    assert_eq!(status(), (KeyringState::Ready, CheckState::Ready));

    // B1: Wallet hangs -> input must STILL report CheckState::Ready.
    wallet.state.lock().unwrap().hang_method = Some("ReadAlias");
    let (wallet_state, input_state) = status();
    assert_eq!(wallet_state, KeyringState::Unavailable);
    assert_eq!(
        input_state,
        CheckState::Ready,
        "wallet probe failure must not hide a healthy input method"
    );
    wallet.state.lock().unwrap().hang_method = None;
    assert_eq!(status(), (KeyringState::Ready, CheckState::Ready));

    // B2: Input hangs -> wallet must STILL report KeyringState::Ready AND connection must reset.
    let senders_before = wallet.state.lock().unwrap().senders.len();
    input.hang.store(true, Ordering::SeqCst);
    let (wallet_state, input_state) = status();
    assert_eq!(
        wallet_state,
        KeyringState::Ready,
        "input probe failure must not hide a healthy wallet"
    );
    assert_eq!(input_state, CheckState::Unavailable);
    input.hang.store(false, Ordering::SeqCst);

    // Next wallet read must reconnect on a fresh D-Bus connection because input timeout was not swallowed.
    assert_eq!(
        read("svc", "missing-case")
            .unwrap()
            .unwrap()
            .expose_secret(),
        "val2"
    );
    assert!(
        wallet.state.lock().unwrap().senders.len() > senders_before,
        "status() must reset the cached connection when input probe disconnects/times out"
    );

    drop(input);
    wallet.stop();
}

#[test]
fn missing_bus_address_is_consistent_and_never_autolaunches() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempfile::tempdir().unwrap();
    let sentinel = temp.path().join("autolaunch-triggered");
    let fake_launch = temp.path().join("dbus-launch");
    std::fs::write(
        &fake_launch,
        "#!/bin/sh\ntouch \"$OPENLESS_AUTOLAUNCH_SENTINEL\"\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake_launch, std::fs::Permissions::from_mode(0o700)).unwrap();
    let path_env = format!("{}:/usr/bin:/bin", temp.path().display());

    for address in [None, Some(""), Some("autolaunch:")] {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "passive_secret::tests::no_bus_no_autolaunch_child",
                "--nocapture",
            ])
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .env("XDG_RUNTIME_DIR", temp.path())
            .env("PATH", &path_env)
            .env("OPENLESS_AUTOLAUNCH_SENTINEL", &sentinel)
            .env("OPENLESS_PASSIVE_SECRET_TEST", "no_bus_no_autolaunch_child");
        if let Some(value) = address {
            command.env("DBUS_SESSION_BUS_ADDRESS", value);
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "no-bus child ({address:?}) failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            !sentinel.exists(),
            "libdbus autolaunch must never invoke dbus-launch for {address:?}"
        );
    }
}

#[test]
fn no_bus_no_autolaunch_child() {
    if std::env::var("OPENLESS_PASSIVE_SECRET_TEST").as_deref() != Ok("no_bus_no_autolaunch_child")
    {
        return;
    }
    assert_eq!(
        status(),
        (KeyringState::Unavailable, CheckState::Unavailable)
    );
    assert!(read("com.openless.app", "acct").is_err());
    assert!(write(
        "com.openless.app",
        "acct",
        Some(&SecretValue::new("never-written")),
        Instant::now() + TIMEOUT,
    )
    .is_err());
    assert!(secret_service_absent().is_err());
    assert!(linux_access::unlock_default_vault(Duration::from_millis(200)).is_err());
}

#[test]
fn unset_bus_address_uses_existing_runtime_bus_consistently() {
    use std::io::{BufRead, BufReader};
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};

    let temp = tempfile::tempdir().unwrap();
    std::fs::set_permissions(temp.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let bus_socket = temp.path().join("bus");
    let config = temp.path().join("bus.conf");
    std::fs::write(
        &config,
        format!(
            "<busconfig><type>session</type><listen>unix:path={}</listen><auth>EXTERNAL</auth><policy context=\"default\"><allow send_destination=\"*\"/><allow receive_sender=\"*\"/><allow own=\"*\"/></policy></busconfig>",
            bus_socket.display()
        ),
    )
    .unwrap();
    let mut daemon = Command::new("dbus-daemon")
        .arg("--nofork")
        .arg("--print-address=1")
        .arg(format!("--config-file={}", config.display()))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut address = String::new();
    BufReader::new(daemon.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();

    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "passive_secret::tests::runtime_bus_consistency_child",
            "--nocapture",
        ])
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .env("XDG_RUNTIME_DIR", temp.path())
        .env("OPENLESS_TEST_RUNTIME_BUS", address.trim())
        .env(
            "OPENLESS_PASSIVE_SECRET_TEST",
            "runtime_bus_consistency_child",
        )
        .output()
        .unwrap();

    let _ = daemon.kill();
    let _ = daemon.wait();

    assert!(
        output.status.success(),
        "runtime bus child failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn runtime_bus_consistency_child() {
    if std::env::var("OPENLESS_PASSIVE_SECRET_TEST").as_deref()
        != Ok("runtime_bus_consistency_child")
    {
        return;
    }
    assert!(std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none());
    let bus_addr = std::env::var("OPENLESS_TEST_RUNTIME_BUS").unwrap();
    let wallet = MockWallet::start_at(&bus_addr);

    assert_eq!(status(), (KeyringState::Ready, CheckState::Unavailable));
    assert!(!secret_service_absent().unwrap());
    write(
        "com.openless.app",
        "runtime-acct",
        Some(&SecretValue::new("runtime-secret")),
        Instant::now() + TIMEOUT,
    )
    .unwrap();
    assert_eq!(
        read("com.openless.app", "runtime-acct")
            .unwrap()
            .unwrap()
            .expose_secret(),
        "runtime-secret"
    );
    assert!(linux_access::unlock_default_vault(Duration::from_secs(2)).is_ok());
    wallet.stop();
}
