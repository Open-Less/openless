//! Passive access to the login session's Secret Service. One worker owns the
//! connection. No operation can activate a wallet, unlock it, prompt the user,
//! or cache a secret.
mod session_bus;
use crate::credentials::worker::{unavailable, Request, Worker};
use crate::linux_access::{self, CheckState, KeyringState};
use dbus::arg::{AppendAll, ReadAll, RefArg, Variant};
use dbus::blocking::{BlockingSender, Connection};
use dbus::strings::{BusName, Interface, Member};
use dbus::{Message, Path};
use openless_core::{BackendError, BackendErrorCode, SecretValue};
use session_bus::SessionBus;
pub(crate) use session_bus::{connect_private, ConnectError};
use std::cell::Cell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub(crate) const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_PREFLIGHT_CALL_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_MUTATION_CALL_TIMEOUT: Duration = Duration::from_secs(300);
const STATUS_BUDGET: Duration = Duration::from_millis(500);
const STATUS_PROBE_BUDGET: Duration = Duration::from_millis(200);

const SERVICE: &str = "org.freedesktop.secrets";
const INTERFACE: &str = "org.freedesktop.Secret.Service";
const COLLECTION_INTERFACE: &str = "org.freedesktop.Secret.Collection";
const ITEM_INTERFACE: &str = "org.freedesktop.Secret.Item";
const SESSION_INTERFACE: &str = "org.freedesktop.Secret.Session";
const PROMPT_INTERFACE: &str = "org.freedesktop.Secret.Prompt";
const PROPERTIES_INTERFACE: &str = "org.freedesktop.DBus.Properties";
const OBJECT: &str = "/org/freedesktop/secrets";
const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";

const ITEM_LABEL_PROPERTY: &str = "org.freedesktop.Secret.Item.Label";
const ITEM_ATTRIBUTES_PROPERTY: &str = "org.freedesktop.Secret.Item.Attributes";
const SECRET_CONTENT_TYPE: &str = "application/octet-stream";
const SESSION_COLLECTION_PREFIX: &str = "/org/freedesktop/secrets/collection/session/";

const ERR_NAME_HAS_NO_OWNER: &str = "org.freedesktop.DBus.Error.NameHasNoOwner";
const ERR_SERVICE_UNKNOWN: &str = "org.freedesktop.DBus.Error.ServiceUnknown";
const ERR_UNKNOWN_OBJECT: &str = "org.freedesktop.DBus.Error.UnknownObject";
const ERR_IS_LOCKED: &str = "org.freedesktop.Secret.Error.IsLocked";
const ERR_NO_SESSION: &str = "org.freedesktop.Secret.Error.NoSession";
const ERR_NO_SUCH_OBJECT: &str = "org.freedesktop.Secret.Error.NoSuchObject";

type SecretTuple = (Path<'static>, Vec<u8>, Vec<u8>, String);
type SecretMap = HashMap<Path<'static>, SecretTuple>;
type SearchResult = (Vec<Path<'static>>, Vec<Path<'static>>);
type CreateItemReply = (Path<'static>, Path<'static>);

static WORKER: Worker<SessionBus> = Worker::new("openless-secret-service");

struct PersistentWallet {
    owner: String,
    collection: Path<'static>,
}

enum Wallet {
    Persistent(PersistentWallet),
    Unavailable(KeyringState),
}

enum Failure {
    /// Local deadline budget expired before sending a D-Bus call.
    BudgetExhausted,
    /// A transport failure, timeout, or protocol error occurred on the bus.
    Disconnected,
    /// A vault or service-level error while the bus connection remains healthy.
    Vault(BackendError),
}

type ResultOnBus<T> = Result<T, Failure>;

enum MutationOutcome {
    Committed,
    PromptRequired(Path<'static>),
    MissingObject,
    OwnerGone,
}

#[derive(Clone, Copy)]
struct Identity<'a> {
    service: &'a str,
    account: &'a str,
}

fn outcome_unknown() -> BackendError {
    BackendError::new(
        BackendErrorCode::OutcomeUnknown,
        "The vault stopped responding during a write. Verify the saved credential before retrying.",
    )
}

fn temporary_vault_error() -> BackendError {
    BackendError::new(
        BackendErrorCode::Persistence,
        "The default wallet is temporary. Select the original persistent wallet to use saved credentials.",
    )
}

fn ambiguous_credentials_error() -> BackendError {
    BackendError::new(
        BackendErrorCode::Persistence,
        "Multiple matching credentials exist. Select the original wallet.",
    )
}

fn validate_identity(service: &str, account: &str) -> Result<(), BackendError> {
    if service.trim().is_empty()
        || account.trim().is_empty()
        || service.contains('\0')
        || account.contains('\0')
    {
        return Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            "Credential service and account must not be empty.",
        ));
    }
    Ok(())
}

fn is_temporary_item(path: &Path<'_>) -> bool {
    linux_access::temporary_collection(path) || path.starts_with(SESSION_COLLECTION_PREFIX)
}

fn is_locked_error(error: &dbus::Error) -> bool {
    error.name() == Some(ERR_IS_LOCKED)
}

fn is_missing_object_error(error: &dbus::Error) -> bool {
    matches!(error.name(), Some(ERR_UNKNOWN_OBJECT | ERR_NO_SUCH_OBJECT))
}

fn is_owner_gone_error(error: &dbus::Error) -> bool {
    matches!(
        error.name(),
        Some(ERR_SERVICE_UNKNOWN | ERR_NAME_HAS_NO_OWNER)
    )
}

fn is_remote_rejection(error: &dbus::Error) -> bool {
    matches!(
        error.name(),
        Some(
            ERR_IS_LOCKED
                | ERR_NO_SUCH_OBJECT
                | ERR_UNKNOWN_OBJECT
                | ERR_SERVICE_UNKNOWN
                | ERR_NAME_HAS_NO_OWNER
                | "org.freedesktop.DBus.Error.UnknownMethod"
                | "org.freedesktop.DBus.Error.UnknownInterface"
                | "org.freedesktop.DBus.Error.UnknownProperty"
                | "org.freedesktop.DBus.Error.InvalidArgs"
                | "org.freedesktop.DBus.Error.AccessDenied"
                | "org.freedesktop.DBus.Error.NotSupported"
        )
    )
}

fn classify_preflight_error(error: &dbus::Error) -> Failure {
    // Never include D-Bus parameters or a service-provided description.
    if is_locked_error(error) {
        Failure::Vault(linux_access::vault_locked_error())
    } else if is_remote_rejection(error) {
        Failure::Vault(unavailable())
    } else {
        Failure::Disconnected
    }
}

fn build_method_call<A: AppendAll>(
    destination: &str,
    path: &Path<'_>,
    interface: &str,
    member: &str,
    args: A,
) -> ResultOnBus<Message> {
    let dest = BusName::new(destination).map_err(|_| Failure::Disconnected)?;
    let iface = Interface::new(interface).map_err(|_| Failure::Disconnected)?;
    let method = Member::new(member).map_err(|_| Failure::Disconnected)?;
    let mut message = Message::method_call(&dest, path, &iface, &method);
    message.set_auto_start(false);
    message.append_all(args);
    Ok(message)
}

fn build_set_secret_message(
    owner: &str,
    item: &Path<'static>,
    session: &Path<'static>,
    secret: &SecretValue,
) -> ResultOnBus<Message> {
    let payload: (&Path<'static>, &[u8], &[u8], &str) = (
        session,
        &[],
        secret.expose_secret().as_bytes(),
        SECRET_CONTENT_TYPE,
    );
    build_method_call(owner, item, ITEM_INTERFACE, "SetSecret", (payload,))
}

fn build_create_item_message(
    wallet: &PersistentWallet,
    session: &Path<'static>,
    identity: Identity<'_>,
    secret: &SecretValue,
) -> ResultOnBus<Message> {
    let mut attributes: HashMap<String, String> = HashMap::with_capacity(2);
    attributes.insert("service".to_owned(), identity.service.to_owned());
    attributes.insert("username".to_owned(), identity.account.to_owned());

    let mut properties: HashMap<&str, Variant<Box<dyn RefArg>>> = HashMap::with_capacity(2);
    properties.insert(
        ITEM_LABEL_PROPERTY,
        Variant(Box::new(format!(
            "keyring:{}@{}",
            identity.account, identity.service
        ))),
    );
    properties.insert(ITEM_ATTRIBUTES_PROPERTY, Variant(Box::new(attributes)));

    let payload: (&Path<'static>, &[u8], &[u8], &str) = (
        session,
        &[],
        secret.expose_secret().as_bytes(),
        SECRET_CONTENT_TYPE,
    );
    build_method_call(
        &wallet.owner,
        &wallet.collection,
        COLLECTION_INTERFACE,
        "CreateItem",
        // Preflight SearchItems already ensured no matching item exists. Pass
        // replace = false so a racing or late-arriving CreateItem can never
        // silently overwrite another entry.
        (properties, payload, false),
    )
}

fn build_delete_message(owner: &str, item: &Path<'static>) -> ResultOnBus<Message> {
    build_method_call(owner, item, ITEM_INTERFACE, "Delete", ())
}

fn run<T: Send + 'static>(
    deadline: Instant,
    operation: impl FnOnce(&Access<'_>, &Request) -> ResultOnBus<T> + Send + 'static,
) -> Result<T, BackendError> {
    if crate::sandbox_secret::sandboxed() {
        return Err(unavailable());
    }
    WORKER.run(deadline, move |cache, request| {
        let (result, disconnected) = match cache.connect(deadline).ok_or(Failure::Disconnected) {
            Ok(connection) => {
                let access = Access::new(connection, deadline);
                let result = operation(&access, request);
                let disconnected =
                    access.dirty.get() || matches!(result, Err(Failure::Disconnected));
                (result, disconnected)
            }
            Err(failure) => (Err(failure), true),
        };
        if disconnected {
            cache.disconnect();
        }
        match result {
            Ok(value) => Ok(value),
            Err(Failure::Vault(error)) => Err(error),
            Err(Failure::Disconnected | Failure::BudgetExhausted) => Err(unavailable()),
        }
    })
}

struct Access<'a> {
    connection: &'a Connection,
    deadline: Instant,
    dirty: Cell<bool>,
}

impl<'a> Access<'a> {
    fn new(connection: &'a Connection, deadline: Instant) -> Self {
        Self {
            connection,
            deadline,
            dirty: Cell::new(false),
        }
    }

    fn preflight_timeout(&self) -> ResultOnBus<Duration> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining < Duration::from_millis(1) {
            return Err(Failure::BudgetExhausted);
        }
        Ok(remaining.min(MAX_PREFLIGHT_CALL_TIMEOUT))
    }

    fn mutation_timeout(&self) -> Option<Duration> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining < Duration::from_millis(1) {
            return None;
        }
        Some(remaining.min(MAX_MUTATION_CALL_TIMEOUT))
    }

    fn require_mutation_budget(&self) -> ResultOnBus<()> {
        if self.mutation_timeout().is_none() {
            return Err(Failure::BudgetExhausted);
        }
        Ok(())
    }

    fn call_preflight_raw<R: ReadAll, A: AppendAll>(
        &self,
        destination: &str,
        path: &Path<'_>,
        interface: &str,
        member: &str,
        args: A,
    ) -> ResultOnBus<Result<R, dbus::Error>> {
        let timeout = self.preflight_timeout()?;
        let message = build_method_call(destination, path, interface, member, args)?;
        match self.connection.send_with_reply_and_block(message, timeout) {
            Ok(reply) => match R::read(&mut reply.iter_init()) {
                Ok(value) => Ok(Ok(value)),
                Err(_) => Err(Failure::Disconnected),
            },
            Err(error) => Ok(Err(error)),
        }
    }

    fn property_bool(
        &self,
        owner: &str,
        path: &Path<'_>,
        interface: &str,
        property: &str,
    ) -> ResultOnBus<Result<bool, dbus::Error>> {
        let raw: Result<(Variant<bool>,), dbus::Error> = self.call_preflight_raw(
            owner,
            path,
            PROPERTIES_INTERFACE,
            "Get",
            (interface, property),
        )?;
        Ok(raw.map(|(Variant(value),)| value))
    }

    fn owner(&self, name: &str) -> ResultOnBus<Option<String>> {
        let path = Path::new(BUS_PATH).map_err(|_| Failure::Disconnected)?;
        let raw: Result<(String,), dbus::Error> =
            self.call_preflight_raw(BUS, &path, BUS, "GetNameOwner", (name,))?;
        match raw {
            Ok((owner,)) => Ok(Some(owner)),
            Err(error) if error.name() == Some(ERR_NAME_HAS_NO_OWNER) => Ok(None),
            Err(error) => Err(classify_preflight_error(&error)),
        }
    }

    fn ensure_owner_unchanged(&self, expected: &str) -> ResultOnBus<()> {
        match self.owner(SERVICE)? {
            Some(current) if current == expected => Ok(()),
            _ => Err(Failure::Vault(unavailable())),
        }
    }

    fn wallet(&self) -> ResultOnBus<Wallet> {
        let Some(owner) = self.owner(SERVICE)? else {
            return Ok(Wallet::Unavailable(KeyringState::MissingService));
        };
        let object = Path::new(OBJECT).map_err(|_| Failure::Disconnected)?;
        let raw: Result<(Path<'static>,), dbus::Error> =
            self.call_preflight_raw(&owner, &object, INTERFACE, "ReadAlias", ("default",))?;
        let (path,) = raw.map_err(|error| classify_preflight_error(&error))?;
        if path == "/" {
            return Ok(Wallet::Unavailable(KeyringState::MissingCollection));
        }
        if linux_access::temporary_collection(&path) {
            return Ok(Wallet::Unavailable(KeyringState::TemporaryVault));
        }
        let locked = self
            .property_bool(&owner, &path, COLLECTION_INTERFACE, "Locked")?
            .map_err(|error| classify_preflight_error(&error))?;
        if locked {
            return Ok(Wallet::Unavailable(KeyringState::Locked));
        }
        Ok(Wallet::Persistent(PersistentWallet {
            owner,
            collection: path,
        }))
    }

    fn persistent_wallet(&self) -> ResultOnBus<PersistentWallet> {
        match self.wallet()? {
            Wallet::Persistent(wallet) => Ok(wallet),
            Wallet::Unavailable(reason) => Err(Failure::Vault(match reason {
                KeyringState::Locked => linux_access::vault_locked_error(),
                KeyringState::TemporaryVault => temporary_vault_error(),
                _ => unavailable(),
            })),
        }
    }

    fn input(&self) -> ResultOnBus<bool> {
        let Some(owner) = self.owner(crate::fcitx5::DESTINATION)? else {
            return Ok(false);
        };
        let path = Path::new(crate::fcitx5::OBJECT_PATH).map_err(|_| Failure::Disconnected)?;
        let raw: Result<(String,), dbus::Error> = self.call_preflight_raw(
            &owner,
            &path,
            "org.freedesktop.DBus.Introspectable",
            "Introspect",
            (),
        )?;
        match raw {
            Ok((xml,)) => Ok(linux_access::input_interface_ready(&xml)),
            Err(error) if is_remote_rejection(&error) => Ok(false),
            Err(_) => Err(Failure::Disconnected),
        }
    }

    fn search_items(&self, owner: &str, identity: Identity<'_>) -> ResultOnBus<SearchResult> {
        let object = Path::new(OBJECT).map_err(|_| Failure::Disconnected)?;
        let attributes = HashMap::from([
            ("service", identity.service),
            ("username", identity.account),
        ]);
        let raw: Result<SearchResult, dbus::Error> =
            self.call_preflight_raw(owner, &object, INTERFACE, "SearchItems", (attributes,))?;
        raw.map_err(|error| classify_preflight_error(&error))
    }

    fn find_unique_item(
        &self,
        owner: &str,
        identity: Identity<'_>,
    ) -> ResultOnBus<Option<Path<'static>>> {
        let (unlocked, locked) = self.search_items(owner, identity)?;
        if !locked.is_empty() {
            return Err(Failure::Vault(linux_access::vault_locked_error()));
        }
        match unlocked.as_slice() {
            [] => Ok(None),
            [item] => {
                if item == "/" {
                    return Err(Failure::Disconnected);
                }
                if is_temporary_item(item) {
                    return Err(Failure::Vault(temporary_vault_error()));
                }
                Ok(Some(item.clone()))
            }
            _ => Err(Failure::Vault(ambiguous_credentials_error())),
        }
    }

    fn open_session(&self, owner: &str) -> ResultOnBus<Path<'static>> {
        let object = Path::new(OBJECT).map_err(|_| Failure::Disconnected)?;
        let raw: Result<(Variant<Box<dyn RefArg>>, Path<'static>), dbus::Error> = self
            .call_preflight_raw(
                owner,
                &object,
                INTERFACE,
                "OpenSession",
                ("plain", Variant("")),
            )?;
        match raw {
            Ok((_, session)) if session != "/" => Ok(session),
            Ok(_) => Err(Failure::Disconnected),
            Err(error) => Err(classify_preflight_error(&error)),
        }
    }

    fn close_session_best_effort(&self, owner: &str, session: &Path<'static>) {
        if self.dirty.get() {
            return;
        }
        let Ok(timeout) = self.preflight_timeout() else {
            self.dirty.set(true);
            return;
        };
        let Ok(message) = build_method_call(owner, session, SESSION_INTERFACE, "Close", ()) else {
            self.dirty.set(true);
            return;
        };
        if self
            .connection
            .send_with_reply_and_block(message, timeout)
            .is_err_and(|error| !is_owner_gone_error(&error))
        {
            self.dirty.set(true);
        }
    }

    fn dismiss_prompt_best_effort(&self, owner: &str, prompt: &Path<'static>) {
        if self.dirty.get() {
            return;
        }
        let Ok(timeout) = self.preflight_timeout() else {
            self.dirty.set(true);
            return;
        };
        let Ok(message) = build_method_call(owner, prompt, PROMPT_INTERFACE, "Dismiss", ()) else {
            self.dirty.set(true);
            return;
        };
        if self
            .connection
            .send_with_reply_and_block(message, timeout)
            .is_err_and(|error| !is_remote_rejection(&error))
        {
            self.dirty.set(true);
        }
    }

    fn classify_missing_read_item(
        &self,
        wallet: &PersistentWallet,
        identity: Identity<'_>,
        item: &Path<'static>,
    ) -> ResultOnBus<Option<SecretValue>> {
        if self.dirty.get() {
            return Err(Failure::Disconnected);
        }
        match self.property_bool(&wallet.owner, item, ITEM_INTERFACE, "Locked")? {
            Ok(true) => Err(Failure::Vault(linux_access::vault_locked_error())),
            Ok(false) => Err(Failure::Vault(
                BackendError::new(
                    BackendErrorCode::Persistence,
                    "The credential could not be read from the active wallet.",
                )
                .retryable(true),
            )),
            Err(error) if is_locked_error(&error) => {
                Err(Failure::Vault(linux_access::vault_locked_error()))
            }
            Err(error) if is_missing_object_error(&error) => {
                match self.property_bool(
                    &wallet.owner,
                    &wallet.collection,
                    COLLECTION_INTERFACE,
                    "Locked",
                )? {
                    Ok(true) => return Err(Failure::Vault(linux_access::vault_locked_error())),
                    Ok(false) => {}
                    Err(error) => return Err(classify_preflight_error(&error)),
                }
                let (unlocked, locked) = self.search_items(&wallet.owner, identity)?;
                if !locked.is_empty() {
                    Err(Failure::Vault(linux_access::vault_locked_error()))
                } else if unlocked.is_empty() {
                    Ok(None)
                } else if unlocked.len() > 1 {
                    Err(Failure::Vault(ambiguous_credentials_error()))
                } else {
                    Err(Failure::Vault(
                        BackendError::new(
                            BackendErrorCode::Persistence,
                            "The credential changed while reading the active wallet.",
                        )
                        .retryable(true),
                    ))
                }
            }
            Err(error) => Err(classify_preflight_error(&error)),
        }
    }

    fn read(&self, identity: Identity<'_>) -> ResultOnBus<Option<SecretValue>> {
        let wallet = self.persistent_wallet()?;
        let Some(item) = self.find_unique_item(&wallet.owner, identity)? else {
            return Ok(None);
        };

        // If GetSecrets or Close fails or the deadline elapses, marking dirty
        // disconnects the client to release the server session, including a late
        // OpenSession.
        let session = self.open_session(&wallet.owner)?;
        let object = Path::new(OBJECT).map_err(|_| {
            self.dirty.set(true);
            Failure::Disconnected
        })?;
        let raw: Result<(SecretMap,), dbus::Error> = match self.call_preflight_raw(
            &wallet.owner,
            &object,
            INTERFACE,
            "GetSecrets",
            (vec![item.clone()], session.clone()),
        ) {
            Ok(raw) => raw,
            Err(failure) => {
                self.dirty.set(true);
                return Err(failure);
            }
        };
        let mut secrets = match raw {
            Ok((secrets,)) => {
                self.close_session_best_effort(&wallet.owner, &session);
                secrets
            }
            Err(error) if is_owner_gone_error(&error) => {
                return Err(Failure::Vault(unavailable()));
            }
            Err(error) if error.name() == Some(ERR_NO_SESSION) => {
                return Err(Failure::Disconnected);
            }
            Err(error) if is_missing_object_error(&error) => {
                self.close_session_best_effort(&wallet.owner, &session);
                return self.classify_missing_read_item(&wallet, identity, &item);
            }
            Err(error) => {
                let failure = classify_preflight_error(&error);
                if matches!(failure, Failure::Disconnected) {
                    self.dirty.set(true);
                } else {
                    self.close_session_best_effort(&wallet.owner, &session);
                }
                return Err(failure);
            }
        };
        let extracted = secrets.remove(&item);
        for (_, (_, _, mut extra, _)) in secrets {
            extra.fill(0);
        }
        let Some((returned, parameters, mut bytes, _)) = extracted else {
            return self.classify_missing_read_item(&wallet, identity, &item);
        };
        if returned != session || !parameters.is_empty() {
            bytes.fill(0);
            return Err(Failure::Disconnected);
        }
        let value = String::from_utf8(bytes).map_err(|error| {
            let mut invalid = error.into_bytes();
            invalid.fill(0);
            Failure::Vault(BackendError::new(
                BackendErrorCode::Persistence,
                "Credential is not valid UTF-8",
            ))
        })?;
        Ok(Some(SecretValue::new(value)))
    }

    fn classify_mutation_error(
        &self,
        error: &dbus::Error,
    ) -> Result<MutationOutcome, BackendError> {
        if is_locked_error(error) {
            return Err(linux_access::vault_locked_error());
        }
        if is_missing_object_error(error) {
            return Ok(MutationOutcome::MissingObject);
        }
        if is_owner_gone_error(error) {
            return Ok(MutationOutcome::OwnerGone);
        }
        if error.name() == Some(ERR_NO_SESSION) {
            self.dirty.set(true);
            return Err(unavailable());
        }
        if is_remote_rejection(error) {
            return Err(unavailable());
        }
        self.dirty.set(true);
        Err(outcome_unknown())
    }

    fn dispatch_set_secret(&self, message: Message) -> Result<MutationOutcome, BackendError> {
        let Some(timeout) = self.mutation_timeout() else {
            return Err(unavailable());
        };
        match self.connection.send_with_reply_and_block(message, timeout) {
            Ok(_) => Ok(MutationOutcome::Committed),
            Err(error) => self.classify_mutation_error(&error),
        }
    }

    fn dispatch_create_item(&self, message: Message) -> Result<MutationOutcome, BackendError> {
        let Some(timeout) = self.mutation_timeout() else {
            return Err(unavailable());
        };
        match self.connection.send_with_reply_and_block(message, timeout) {
            Ok(reply) => match CreateItemReply::read(&mut reply.iter_init()) {
                Ok((item, prompt)) => {
                    if prompt == "/" && item != "/" {
                        Ok(MutationOutcome::Committed)
                    } else if item == "/" && prompt != "/" {
                        Ok(MutationOutcome::PromptRequired(prompt))
                    } else {
                        self.dirty.set(true);
                        Err(outcome_unknown())
                    }
                }
                Err(_) => {
                    self.dirty.set(true);
                    Err(outcome_unknown())
                }
            },
            Err(error) => self.classify_mutation_error(&error),
        }
    }

    fn dispatch_delete(&self, message: Message) -> Result<MutationOutcome, BackendError> {
        let Some(timeout) = self.mutation_timeout() else {
            return Err(unavailable());
        };
        match self.connection.send_with_reply_and_block(message, timeout) {
            Ok(reply) => match <(Path<'static>,) as ReadAll>::read(&mut reply.iter_init()) {
                Ok((prompt,)) => {
                    if prompt == "/" {
                        Ok(MutationOutcome::Committed)
                    } else {
                        Ok(MutationOutcome::PromptRequired(prompt))
                    }
                }
                Err(_) => {
                    self.dirty.set(true);
                    Err(outcome_unknown())
                }
            },
            Err(error) => self.classify_mutation_error(&error),
        }
    }

    fn check_locked_or_unavailable(
        &self,
        wallet: &PersistentWallet,
        identity: Identity<'_>,
    ) -> ResultOnBus<()> {
        if self.dirty.get() {
            return Err(Failure::Disconnected);
        }
        match self.property_bool(
            &wallet.owner,
            &wallet.collection,
            COLLECTION_INTERFACE,
            "Locked",
        )? {
            Ok(true) => return Err(Failure::Vault(linux_access::vault_locked_error())),
            Ok(false) => {}
            Err(error) => return Err(classify_preflight_error(&error)),
        }
        let (_, locked) = self.search_items(&wallet.owner, identity)?;
        if !locked.is_empty() {
            Err(Failure::Vault(linux_access::vault_locked_error()))
        } else {
            Err(Failure::Vault(unavailable()))
        }
    }

    fn finish_mutation(
        &self,
        wallet: &PersistentWallet,
        identity: Identity<'_>,
        outcome: MutationOutcome,
    ) -> ResultOnBus<()> {
        match outcome {
            MutationOutcome::Committed => Ok(()),
            MutationOutcome::PromptRequired(prompt) => {
                self.dismiss_prompt_best_effort(&wallet.owner, &prompt);
                Err(Failure::Vault(linux_access::vault_locked_error()))
            }
            MutationOutcome::MissingObject => self.check_locked_or_unavailable(wallet, identity),
            MutationOutcome::OwnerGone => Err(Failure::Vault(unavailable())),
        }
    }

    fn write_with_session(
        &self,
        wallet: &PersistentWallet,
        session: &Path<'static>,
        identity: Identity<'_>,
        secret: &SecretValue,
        existing: Option<&Path<'static>>,
        request: &Request,
    ) -> ResultOnBus<MutationOutcome> {
        self.ensure_owner_unchanged(&wallet.owner)?;
        self.require_mutation_budget()?;
        match existing {
            Some(item) => {
                let message = build_set_secret_message(&wallet.owner, item, session, secret)?;
                request
                    .write(|| self.dispatch_set_secret(message))
                    .map_err(Failure::Vault)
            }
            None => {
                let message = build_create_item_message(wallet, session, identity, secret)?;
                request
                    .write(|| self.dispatch_create_item(message))
                    .map_err(Failure::Vault)
            }
        }
    }

    fn write(
        &self,
        identity: Identity<'_>,
        value: Option<&SecretValue>,
        request: &Request,
    ) -> ResultOnBus<()> {
        let wallet = self.persistent_wallet()?;
        let existing = self.find_unique_item(&wallet.owner, identity)?;
        match (value, existing) {
            (None, None) => {
                self.ensure_owner_unchanged(&wallet.owner)?;
                Ok(())
            }
            (None, Some(item)) => {
                self.ensure_owner_unchanged(&wallet.owner)?;
                self.require_mutation_budget()?;
                let message = build_delete_message(&wallet.owner, &item)?;
                let outcome = request
                    .write(|| self.dispatch_delete(message))
                    .map_err(Failure::Vault)?;
                self.finish_mutation(&wallet, identity, outcome)
            }
            (Some(secret), existing) => {
                let session = self.open_session(&wallet.owner)?;
                let outcome = self.write_with_session(
                    &wallet,
                    &session,
                    identity,
                    secret,
                    existing.as_ref(),
                    request,
                );
                match outcome {
                    Ok(MutationOutcome::OwnerGone) => Err(Failure::Vault(unavailable())),
                    Ok(outcome) => {
                        self.close_session_best_effort(&wallet.owner, &session);
                        self.finish_mutation(&wallet, identity, outcome)
                    }
                    Err(failure) => {
                        if matches!(failure, Failure::Disconnected | Failure::BudgetExhausted) {
                            self.dirty.set(true);
                        } else {
                            self.close_session_best_effort(&wallet.owner, &session);
                        }
                        Err(failure)
                    }
                }
            }
        }
    }
}

pub(crate) fn status() -> (KeyringState, CheckState) {
    if crate::sandbox_secret::sandboxed() || session_bus::current_address().is_none() {
        return (KeyringState::Unavailable, CheckState::Unavailable);
    }
    let deadline = Instant::now() + STATUS_BUDGET;
    WORKER
        .run(deadline, move |cache, _| {
            let wallet_deadline = (Instant::now() + STATUS_PROBE_BUDGET).min(deadline);
            let wallet = match cache.connect(wallet_deadline).ok_or(Failure::Disconnected) {
                Ok(connection) => {
                    let access = Access::new(connection, wallet_deadline);
                    let result = access.wallet();
                    if access.dirty.get() || matches!(result, Err(Failure::Disconnected)) {
                        cache.disconnect();
                    }
                    match result {
                        Ok(Wallet::Persistent(_)) => KeyringState::Ready,
                        Ok(Wallet::Unavailable(state)) => state,
                        Err(_) => KeyringState::Unavailable,
                    }
                }
                Err(_) => {
                    cache.disconnect();
                    return Ok((KeyringState::Unavailable, CheckState::Unavailable));
                }
            };

            let input_deadline = (Instant::now() + STATUS_PROBE_BUDGET).min(deadline);
            let input = if input_deadline.saturating_duration_since(Instant::now())
                < Duration::from_millis(1)
            {
                CheckState::Unavailable
            } else {
                match cache.connect(input_deadline).ok_or(Failure::Disconnected) {
                    Ok(connection) => {
                        let access = Access::new(connection, input_deadline);
                        let result = access.input();
                        if access.dirty.get() || matches!(result, Err(Failure::Disconnected)) {
                            cache.disconnect();
                        }
                        match result {
                            Ok(true) => CheckState::Ready,
                            Ok(false) | Err(_) => CheckState::Unavailable,
                        }
                    }
                    Err(_) => {
                        cache.disconnect();
                        CheckState::Unavailable
                    }
                }
            };

            Ok((wallet, input))
        })
        .unwrap_or((KeyringState::Unavailable, CheckState::Unavailable))
}

pub(crate) fn secret_service_absent() -> Result<bool, BackendError> {
    run(Instant::now() + TIMEOUT, |access, _| {
        if access.owner(SERVICE)?.is_some() {
            return Ok(false);
        }
        let path = Path::new(BUS_PATH).map_err(|_| Failure::Disconnected)?;
        let raw: Result<(Vec<String>,), dbus::Error> =
            access.call_preflight_raw(BUS, &path, BUS, "ListActivatableNames", ())?;
        let (names,) = raw.map_err(|error| classify_preflight_error(&error))?;
        Ok(!names.iter().any(|name| name == SERVICE) && access.owner(SERVICE)?.is_none())
    })
}

pub(crate) fn read(service: &str, account: &str) -> Result<Option<SecretValue>, BackendError> {
    read_until(service, account, Instant::now() + TIMEOUT)
}

pub(crate) fn read_until(
    service: &str,
    account: &str,
    deadline: Instant,
) -> Result<Option<SecretValue>, BackendError> {
    validate_identity(service, account)?;
    let (service, account) = (service.to_owned(), account.to_owned());
    let result = run(deadline, move |access, _| {
        access.read(Identity {
            service: &service,
            account: &account,
        })
    });
    if result.is_err() {
        linux_access::invalidate_status();
    }
    result
}

pub(crate) fn write(
    service: &str,
    account: &str,
    value: Option<&SecretValue>,
    deadline: Instant,
) -> Result<(), BackendError> {
    validate_identity(service, account)?;
    let (service, account) = (service.to_owned(), account.to_owned());
    let value = value.cloned();
    let result = run(deadline, move |access, request| {
        access.write(
            Identity {
                service: &service,
                account: &account,
            },
            value.as_ref(),
            request,
        )
    });
    if result.is_err() {
        linux_access::invalidate_status();
    }
    result
}

#[cfg(test)]
mod tests;
