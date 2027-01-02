//! Read-only compatibility with the official OpenLess SIWC profile.
//! A missing identity permits first run. Unreadable data must remain retryable.
use super::{Registration, Tokens};
use openless_credentials_contract::{CredentialError, ItemKey, SecureItems};
use openless_providers_contract::ProviderError::{self, InvalidResponse, ServiceUnavailable};
use openless_values::ChannelId;
use serde::{Deserialize, de::IgnoredAny};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    time::{SystemTime, UNIX_EPOCH},
};
use zeroize::{ZeroizeOnDrop, Zeroizing};

const MAX_PAYLOAD: usize = 3_600_000;
const CHUNK: usize = 900;
const MAX_CHUNKS: usize = 4096;
const ISSUER: &str = "https://auth.openai.com";

#[derive(Deserialize)]
struct Head {
    generation: String,
    chunks: usize,
}

#[derive(Deserialize, ZeroizeOnDrop)]
#[serde(transparent)]
struct Part(String);

#[derive(Deserialize)]
struct Profile {
    host_id: String,
    channels: BTreeMap<String, Binding>,
    registrations: BTreeMap<String, Account>,
}

#[derive(Deserialize)]
struct Binding {
    registration: Option<String>,
    attempt: Option<String>,
}

#[derive(Deserialize)]
struct Account {
    id: String,
    issuer: String,
    subject: String,
    client_id: String,
    email: Option<String>,
    tokens: Option<Grant>,
    refreshing: Option<IgnoredAny>,
    revocation_confirmed: Option<bool>,
}
#[derive(Deserialize, ZeroizeOnDrop)]
struct Grant {
    access: String,
    refresh: String,
    expires_at: u64,
    scopes: Vec<String>,
}

type Secret = Zeroizing<Box<[u8]>>;
struct Source<'a> {
    items: &'a dyn SecureItems,
    namespace: String,
}
impl Source<'_> {
    async fn read(&self, account: &str, max: usize) -> Result<Option<Secret>, ProviderError> {
        let key = ItemKey {
            namespace: self.namespace.clone(),
            account: account.to_owned(),
        };
        match self.items.read(key).await {
            Ok(value) => {
                let secret = Zeroizing::new(value.0);
                if secret.len() > max {
                    return Err(InvalidResponse);
                }
                Ok(Some(secret))
            }
            Err(CredentialError::Missing) => Ok(None),
            Err(_) => Err(ServiceUnavailable),
        }
    }

    async fn profile(&self) -> Result<Option<Profile>, ProviderError> {
        // On macOS the entire generation is one atomic keychain value.
        // The wrapper contains JSON-escaped chunks and can include old keys.
        if let Some(bytes) = self.read("vault.v1", MAX_PAYLOAD * 8).await? {
            let parts: BTreeMap<String, Part> =
                serde_json::from_slice(&bytes).map_err(|_| InvalidResponse)?;
            let Some(head) = parts.get("head") else {
                return Ok(None);
            };
            let manifest = Head::parse(head.0.as_bytes())?;
            let mut body = manifest.buffer();
            for key in manifest.keys() {
                let part = parts.get(&key).ok_or(InvalidResponse)?;
                append(&mut body, part.0.as_bytes())?;
            }
            return parse(&body).map(Some);
        }

        // In the per-item layout another running release can rotate the
        // generation. Never combine chunks across different committed heads.
        for _ in 0..4 {
            let Some(head) = self.read("head", 1024).await? else {
                return Ok(None);
            };
            let manifest = Head::parse(&head)?;
            let mut body = manifest.buffer();
            let mut complete = true;
            for key in manifest.keys() {
                let Some(part) = self.read(&key, CHUNK).await? else {
                    complete = false;
                    break;
                };
                append(&mut body, &part)?;
            }
            if self.read("head", 1024).await?.as_deref() != Some(&*head) {
                continue;
            }
            if !complete {
                return Err(InvalidResponse);
            }
            return parse(&body).map(Some);
        }
        Err(ServiceUnavailable)
    }
}

impl Head {
    fn parse(bytes: &[u8]) -> Result<Self, ProviderError> {
        let head: Self = serde_json::from_slice(bytes).map_err(|_| InvalidResponse)?;
        if !(1..=MAX_CHUNKS).contains(&head.chunks)
            || uuid::Uuid::parse_str(&head.generation).is_err()
            || head.generation.len() != 36
        {
            return Err(InvalidResponse);
        }
        Ok(head)
    }
    fn keys(&self) -> impl Iterator<Item = String> {
        (0..self.chunks).map(|i| format!("{}.{i}", self.generation))
    }
    fn buffer(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(Vec::with_capacity((self.chunks * CHUNK).min(MAX_PAYLOAD)))
    }
}
fn append(body: &mut Vec<u8>, part: &[u8]) -> Result<(), ProviderError> {
    if part.is_empty() || part.len() > CHUNK || body.len() + part.len() > MAX_PAYLOAD {
        return Err(InvalidResponse);
    }
    body.extend_from_slice(part);
    Ok(())
}
fn parse(bytes: &[u8]) -> Result<Profile, ProviderError> {
    let profile: Profile = serde_json::from_slice(bytes).map_err(|_| InvalidResponse)?;
    let id = profile
        .host_id
        .strip_prefix("urn:uuid:")
        .ok_or(InvalidResponse)?;
    if uuid::Uuid::parse_str(id).is_err() || id.len() != 36 {
        return Err(InvalidResponse);
    }
    Ok(profile)
}
fn source<'a>(items: &'a dyn SecureItems, identity: &str) -> Source<'a> {
    Source {
        items,
        namespace: format!("{identity}.siwc"),
    }
}

pub(super) async fn host_id(
    items: &dyn SecureItems,
    identity: &str,
) -> Result<Option<String>, ProviderError> {
    Ok(source(items, identity).profile().await?.map(|p| p.host_id))
}

fn channel_id(name: &str) -> ChannelId {
    // Same durable identity as the storage adapter's official channel import.
    let digest = Sha256::digest(format!("llm/{name}"));
    ChannelId(u64::from_be_bytes(
        digest[..8].try_into().expect("SHA-256 prefix"),
    ))
}
pub(super) async fn load(
    items: &dyn SecureItems,
    identity: &str,
    channel: ChannelId,
) -> Result<Option<Registration>, ProviderError> {
    let Some(mut profile) = source(items, identity).profile().await? else {
        return Ok(None);
    };
    let mut matches = profile
        .channels
        .into_iter()
        .filter(|(name, _)| channel_id(name) == channel);
    let Some((_, binding)) = matches.next() else {
        return Ok(None);
    };
    if matches.next().is_some() {
        return Err(InvalidResponse);
    }
    if binding.attempt.is_some() {
        return Err(ServiceUnavailable);
    }
    let Some(id) = binding.registration else {
        return Ok(None);
    };
    let account = profile.registrations.remove(&id).ok_or(InvalidResponse)?;
    if account.id != id {
        return Err(InvalidResponse);
    }
    if account.refreshing.is_some() {
        return Err(ServiceUnavailable);
    }
    let Some(mut grant) = account.tokens else {
        return Ok(None);
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| ServiceUnavailable)?
        .as_secs();
    let approved = ["resource.invoke", "chatgpt.tokens.use.direct"]
        .iter()
        .all(|required| grant.scopes.iter().any(|actual| actual == required));
    if account.issuer != ISSUER
        || account.revocation_confirmed == Some(true)
        || !approved
        || account.subject.trim().is_empty()
        || account.client_id.trim().is_empty()
        || grant.access.trim().is_empty()
        || !grant.access.bytes().all(|b| b.is_ascii_graphic())
        || grant.expires_at <= now && grant.refresh.trim().is_empty()
        || !grant.refresh.bytes().all(|b| b.is_ascii_graphic())
    {
        return Ok(None);
    }
    Ok(Some(Registration {
        subject: account.subject,
        client_id: account.client_id,
        email: account.email.unwrap_or_default(),
        tokens: Some(Tokens {
            access: std::mem::take(&mut grant.access),
            refresh: std::mem::take(&mut grant.refresh),
            expires_at: grant.expires_at,
        }),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_credentials_contract::{ProtectedValue, VaultResult};
    use serde_json::{Value, json};
    use std::{
        collections::BTreeMap,
        sync::atomic::{AtomicBool, Ordering::SeqCst},
    };

    const BUNDLE: &str = "test.openless";
    const PROFILE: ChannelId = ChannelId(2_752_289_662_473_640_541);
    const HOST: &str = "urn:uuid:f7acee66-404b-4078-adff-b75f0cced912";
    const GENERATION: &str = "4f993414-5e94-437e-a783-d10ff73a1418";

    struct Fixture {
        records: BTreeMap<String, String>,
        locked: bool,
        changed: AtomicBool,
    }
    impl SecureItems for Fixture {
        fn read(&self, key: ItemKey) -> VaultResult<'_, ProtectedValue> {
            Box::pin(async move {
                assert_eq!(key.namespace, "test.openless.siwc");
                if self.locked {
                    return Err(CredentialError::Locked);
                }
                if key.account == "head" && self.changed.swap(false, SeqCst) {
                    let switched =
                        json!({"generation":"f7acee66-404b-4078-adff-b75f0cced912","chunks":1});
                    return Ok(ProtectedValue(switched.to_string().into_bytes().into()));
                }
                self.records
                    .get(&key.account)
                    .map(|s| ProtectedValue(s.as_bytes().into()))
                    .ok_or(CredentialError::Missing)
            })
        }
        fn write(&self, _: ItemKey, _: ProtectedValue) -> VaultResult<'_, ()> {
            panic!("the official profile is read-only")
        }
        fn remove(&self, _: ItemKey) -> VaultResult<'_, ()> {
            panic!("the official profile is read-only")
        }
    }
    fn account() -> Value {
        json!({
            "host_id":HOST,
            "channels":{"first":{"registration":"id-1","attempt":null},"second":{"registration":null}},
            "registrations":{"id-1":{
                "id":"id-1","subject":"example-subject","client_id":"synthetic-client","email":"owner@example.invalid",
                "issuer":"https://auth.openai.com","epoch":2,"welcomed":true,"refreshing":null,"failure":null,
                "tokens":{"access":"synthetic-access","refresh":"synthetic-renewal","id":"unused","nonce":"unused",
                    "expires_at":1,"scopes":["resource.invoke","chatgpt.tokens.use.direct"]}
            }}
        })
    }
    fn fixture(profile: Value, packed: bool) -> Fixture {
        let body = profile.to_string();
        let mut records = BTreeMap::from([
            (
                "head".to_owned(),
                json!({"generation":GENERATION,"chunks":2}).to_string(),
            ),
            (format!("{GENERATION}.0"), body[..120].to_owned()),
            (format!("{GENERATION}.1"), body[120..].to_owned()),
        ]);
        if packed {
            records =
                BTreeMap::from([("vault.v1".into(), serde_json::to_string(&records).unwrap())]);
        }
        Fixture {
            records,
            locked: false,
            changed: false.into(),
        }
    }
    #[tokio::test]
    async fn local_grants_resume_only_for_the_bound_channel_in_either_official_layout() {
        for packed in [true, false] {
            let vault = fixture(account(), packed);
            assert_eq!(
                host_id(&vault, BUNDLE).await.unwrap().as_deref(),
                Some(HOST)
            );
            let signed_in = load(&vault, BUNDLE, PROFILE).await.unwrap().unwrap();
            assert_eq!(signed_in.subject, "example-subject");
            assert_eq!(signed_in.client_id, "synthetic-client");
            assert_eq!(signed_in.email, "owner@example.invalid");
            let tokens = signed_in.tokens.as_ref().unwrap();
            assert!(
                tokens.access == "synthetic-access"
                    && tokens.refresh == "synthetic-renewal"
                    && tokens.expires_at == 1
            );
            assert!(
                load(&vault, BUNDLE, ChannelId(1_856_351_453_025_530_571))
                    .await
                    .unwrap()
                    .is_none()
            );
        }
    }
    #[tokio::test]
    async fn revoked_unrenewable_or_unapproved_grants_are_not_adopted() {
        for (key, value) in [
            ("issuer", json!("https://untrusted.invalid")),
            ("revocation_confirmed", json!(true)),
            ("tokens", Value::Null),
        ] {
            let mut data = account();
            data["registrations"]["id-1"][key] = value;
            assert!(
                load(&fixture(data, true), BUNDLE, PROFILE)
                    .await
                    .unwrap()
                    .is_none()
            );
        }
        for (key, value) in [
            ("scopes", json!(["resource.invoke"])),
            ("scopes", json!(["chatgpt.tokens.use.direct"])),
            ("refresh", json!("")),
        ] {
            let mut data = account();
            data["registrations"]["id-1"]["tokens"][key] = value;
            assert!(
                load(&fixture(data, false), BUNDLE, PROFILE)
                    .await
                    .unwrap()
                    .is_none()
            );
        }
    }
    #[tokio::test]
    async fn corrupt_or_busy_secure_storage_must_not_be_replaced_with_a_new_identity() {
        let mut rotating = account();
        rotating["registrations"]["id-1"]["refreshing"] = json!(["in-progress", 1]);
        assert!(matches!(
            load(&fixture(rotating, true), BUNDLE, PROFILE).await,
            Err(ProviderError::ServiceUnavailable)
        ));
        let mut vault = fixture(account(), false);
        vault.locked = true;
        assert_eq!(
            host_id(&vault, BUNDLE).await.unwrap_err(),
            ProviderError::ServiceUnavailable
        );
        vault.locked = false;
        vault.changed.store(true, SeqCst);
        assert_eq!(
            host_id(&vault, BUNDLE).await.unwrap().as_deref(),
            Some(HOST)
        );
        vault.records.remove(&format!("{GENERATION}.0"));
        assert_eq!(
            host_id(&vault, BUNDLE).await.unwrap_err(),
            ProviderError::InvalidResponse
        );
        vault.records.insert("vault.v1".into(), "{".into());
        assert_eq!(
            host_id(&vault, BUNDLE).await.unwrap_err(),
            ProviderError::InvalidResponse
        );
    }
}
