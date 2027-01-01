//! Domain-separated device keys, recipient slots and authenticated encryption.
use crate::{json, require, Fault, Result};
use argon2::{Algorithm, Argon2, Block, Params, Version};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use ed25519_dalek as ed;
use hkdf::SimpleHkdf;
use ml_dsa::{Keypair, MlDsa65, Signer, Verifier};
use serde::{de::DeserializeOwned, Deserialize, Deserializer, Serialize};
use serde_json::value::{to_raw_value, RawValue};
use sha2::{Digest, Sha256};
use x_wing::{
    DecapsulationKeyRejectNonContrib, Decapsulator, Encapsulate, KeyExport, TryDecapsulate,
};
use zeroize::Zeroizing;

pub type Secret = Zeroizing<[u8; 32]>;
pub const SIGNATURE: usize = 64 + 3309;
pub const SUITE: &str = "OL-EPS/1";
const OVERHEAD: usize = 24 + 16;
const ROUTE: usize = 8 + 32 + OVERHEAD;
pub const SLOT: usize = x_wing::CIPHERTEXT_SIZE + ROUTE + 32 + OVERHEAD;

pub fn encode(bytes: impl AsRef<[u8]>) -> String {
    B64.encode(bytes)
}
pub fn decode(s: &str) -> Result<Vec<u8>> {
    B64.decode(s).map_err(|_| Fault::Format)
}
pub fn hash(bytes: impl AsRef<[u8]>) -> String {
    encode(Sha256::digest(bytes))
}
pub fn fixed<const N: usize>(b: &[u8]) -> Result<[u8; N]> {
    b.try_into().map_err(|_| Fault::Format)
}
pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut out = [0; N];
    getrandom::fill(&mut out).map_err(|_| Fault::Integrity)?;
    Ok(out)
}
pub fn seed() -> Result<Secret> {
    Ok(Zeroizing::new(random()?))
}
pub fn name() -> Result<String> {
    Ok(encode(random::<16>()?))
}

fn derive(seed: &[u8], purpose: &[u8]) -> Result<Secret> {
    let mut out = Zeroizing::new([0; 32]);
    SimpleHkdf::<Sha256>::new(Some(SUITE.as_bytes()), seed)
        .expand(purpose, out.as_mut())
        .map_err(|_| Fault::Integrity)?;
    Ok(out)
}

pub fn seal(key: &Secret, aad: &[u8], plain: &[u8]) -> Result<Vec<u8>> {
    let nonce = random::<24>()?;
    let cipher = XChaCha20Poly1305::new((&**key).into());
    let ciphertext = cipher
        .encrypt(&XNonce::from(nonce), Payload { msg: plain, aad })
        .map_err(|_| Fault::Integrity)?;
    Ok([nonce.as_slice(), &ciphertext].concat())
}

pub fn open(key: &Secret, aad: &[u8], bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    require(bytes.len() >= OVERHEAD, Fault::Integrity)?;
    XChaCha20Poly1305::new((&**key).into())
        .decrypt(
            &XNonce::try_from(&bytes[..24]).map_err(|_| Fault::Format)?,
            Payload {
                msg: &bytes[24..],
                aad,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| Fault::Integrity)
}

fn local_key(pass: &[u8], salt: &[u8]) -> Result<Secret> {
    require((12..=512).contains(&pass.len()), Fault::Format)?;
    let params = Params::new(65536, 3, 4, Some(32)).map_err(|_| Fault::Format)?;
    let mut out = Zeroizing::new([0; 32]);
    let mut memory = Zeroizing::new(vec![Block::default(); 65536]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into_with_memory(pass, salt, out.as_mut(), &mut memory[..])
        .map_err(|_| Fault::Integrity)?;
    Ok(out)
}

// Local seed wrapping is independent of server epochs.
fn local_aad(vault: &str, salt: &[u8]) -> Result<Vec<u8>> {
    json(&(
        SUITE,
        vault,
        "device-seed",
        "local-device",
        0,
        vault,
        ("argon2id", 19, encode(salt), 65536, 3, 4),
    ))
}

/// Optional local second layer inside the OS protected credential store.
pub fn lock(pass: &[u8], identity: &Secret, vault: &str) -> Result<Vec<u8>> {
    let salt = random::<16>()?;
    let aad = local_aad(vault, &salt)?;
    Ok([
        salt.as_slice(),
        &seal(&local_key(pass, &salt)?, &aad, identity.as_ref())?,
    ]
    .concat())
}
pub fn unlock(pass: &[u8], bytes: &[u8], vault: &str) -> Result<Secret> {
    require(bytes.len() == 16 + OVERHEAD + 32, Fault::Format)?;
    let (salt, blob) = bytes.split_at(16);
    let aad = local_aad(vault, salt)?;
    Ok(Zeroizing::new(fixed(&open(
        &local_key(pass, salt)?,
        &aad,
        blob,
    )?)?))
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Public {
    kem: String,
    ed: String,
    ml: String,
}

pub struct Device {
    kem: DecapsulationKeyRejectNonContrib,
    ed: ed::SigningKey,
    ml: ml_dsa::SigningKey<MlDsa65>,
    public: Public,
    pub id: String,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Address {
    pub vault: String,
    pub tip: String,
    pub root: String,
}
impl Address {
    pub fn from_root(root: &Public) -> Result<Self> {
        let root = root.id()?;
        let path = |role: &str| -> Result<String> {
            Ok(encode(&derive(&decode(&root)?, role.as_bytes())?[..16]))
        };
        Ok(Self {
            vault: path("vault")?,
            tip: path("tip")?,
            root,
        })
    }
    // This fixed bootstrap context exists before the encrypted epoch and parent
    // can be read. The inner grant binds the recovered values and this context.
    fn recipient(&self, file: &str, id: &str, ct: &[u8]) -> Result<Vec<u8>> {
        self.aad(
            "recipient",
            file,
            0,
            &self.root,
            &hash(json(&(id, hash(ct)))?),
        )
    }

    pub fn aad(
        &self,
        role: &str,
        file: &str,
        epoch: u64,
        parent: &str,
        extra: &str,
    ) -> Result<Vec<u8>> {
        json(&(SUITE, &self.vault, file, role, epoch, parent, extra))
    }
}

fn transcript(aad: &[u8], body: &[u8]) -> Result<Vec<u8>> {
    json(&(SUITE, "signed", hash(aad), hash(body)))
}

impl Device {
    /// Keep the seed only in a protected device-specific credential store.
    pub fn generate() -> Result<(Self, Secret)> {
        let secret = seed()?;
        Ok((Self::from_seed(&secret)?, secret))
    }
    pub fn from_seed(s: &Secret) -> Result<Self> {
        let kem = DecapsulationKeyRejectNonContrib::from(*derive(s.as_ref(), b"X-Wing-06")?);
        let ed = ed::SigningKey::from_bytes(&*derive(s.as_ref(), b"Ed25519")?);
        let ml =
            ml_dsa::SigningKey::<MlDsa65>::from_seed((&*derive(s.as_ref(), b"ML-DSA-65")?).into());
        let public = Public {
            kem: encode(kem.encapsulation_key().to_bytes()),
            ed: encode(ed.verifying_key().to_bytes()),
            ml: encode(ml.verifying_key().encode()),
        };
        Ok(Self {
            kem,
            ed,
            ml,
            id: public.id()?,
            public,
        })
    }
    pub fn public(&self) -> &Public {
        &self.public
    }
    pub fn sign(&self, aad: &[u8], body: &[u8]) -> Result<Vec<u8>> {
        let msg = transcript(aad, body)?;
        let ed: ed::Signature = self.ed.try_sign(&msg).map_err(|_| Fault::Integrity)?;
        let ml: ml_dsa::Signature<MlDsa65> =
            self.ml.try_sign(&msg).map_err(|_| Fault::Integrity)?;
        Ok([ed.to_bytes().as_slice(), ml.encode().as_slice()].concat())
    }
    pub fn unwrap(&self, addr: &Address, file: &str, slot: &[u8]) -> Result<(Secret, u64, String)> {
        require(slot.len() == SLOT, Fault::Format)?;
        let (ct, rest) = slot.split_at(x_wing::CIPHERTEXT_SIZE);
        let ct_array = x_wing::Ciphertext::try_from(ct).map_err(|_| Fault::Format)?;
        let shared = Zeroizing::new(
            self.kem
                .try_decapsulate(&ct_array)
                .map_err(|_| Fault::Integrity)?,
        );
        let context = addr.recipient(file, &self.id, ct)?;
        let key = derive(&shared, &context)?;
        let route = open(&key, &context, &rest[..ROUTE])?;
        let epoch = u64::from_be_bytes(fixed(&route[..8])?);
        let parent = encode(&route[8..]);
        let aad = addr.aad("grant", file, epoch, &parent, &hash(&context))?;
        let secret = Zeroizing::new(fixed(&open(&key, &aad, &rest[ROUTE..])?)?);
        Ok((secret, epoch, parent))
    }
}
impl Public {
    pub fn id(&self) -> Result<String> {
        Ok(hash(json(self)?))
    }
    pub fn verify(&self, aad: &[u8], body: &[u8], sig: &[u8]) -> Result<()> {
        require(sig.len() == SIGNATURE, Fault::Integrity)?;
        let msg = transcript(aad, body)?;
        let key = ed::VerifyingKey::from_bytes(&fixed(&decode(&self.ed)?)?)
            .map_err(|_| Fault::Integrity)?;
        key.verify_strict(&msg, &ed::Signature::from_bytes(&fixed(&sig[..64])?))
            .map_err(|_| Fault::Integrity)?;
        let ml = ml_dsa::VerifyingKey::<MlDsa65>::new_from_slice(&decode(&self.ml)?)
            .map_err(|_| Fault::Format)?;
        let signature =
            ml_dsa::Signature::<MlDsa65>::try_from(&sig[64..]).map_err(|_| Fault::Integrity)?;
        ml.verify(&msg, &signature).map_err(|_| Fault::Integrity)
    }
    pub fn wrap(
        &self,
        addr: &Address,
        file: &str,
        epoch: u64,
        parent: &str,
        secret: &Secret,
    ) -> Result<Vec<u8>> {
        let recipient = x_wing::EncapsulationKey::try_from(decode(&self.kem)?.as_slice())
            .map_err(|_| Fault::Format)?;
        let (ct, shared) = recipient.encapsulate();
        let shared = Zeroizing::new(shared);
        let context = addr.recipient(file, &self.id()?, &ct)?;
        let key = derive(&shared, &context)?;
        let parent_bytes = fixed::<32>(&decode(parent)?)?;
        let route = [epoch.to_be_bytes().as_slice(), &parent_bytes].concat();
        let aad = addr.aad("grant", file, epoch, parent, &hash(&context))?;
        Ok([
            ct.as_slice(),
            &seal(&key, &context, &route)?,
            &seal(&key, &aad, secret.as_ref())?,
        ]
        .concat())
    }
}

/// Keep original bytes for both signatures. Deserialization also checks that
/// the parsed value has only one valid encoding, including object field order.
#[derive(Clone, Serialize)]
pub(crate) struct Signed<T> {
    raw: Box<RawValue>,
    signature: String,
    #[serde(skip)]
    pub(crate) body: T,
}

impl<'de, T: Serialize + DeserializeOwned> Deserialize<'de> for Signed<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        use serde::de::Error;
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Envelope {
            raw: Box<RawValue>,
            signature: String,
        }
        let Envelope { raw, signature } = Envelope::deserialize(deserializer)?;
        let body: T = serde_json::from_str(raw.get()).map_err(D::Error::custom)?;
        if serde_json::to_string(&body).map_err(D::Error::custom)? != raw.get() {
            return Err(D::Error::custom("noncanonical signed bytes"));
        }
        Ok(Self {
            raw,
            signature,
            body,
        })
    }
}

impl<T: Serialize> Signed<T> {
    pub(crate) fn issue(actor: &Device, aad: &[u8], body: T) -> Result<Self> {
        let raw = to_raw_value(&body).map_err(|_| Fault::Format)?;
        let signature = encode(actor.sign(aad, raw.get().as_bytes())?);
        Ok(Self {
            raw,
            signature,
            body,
        })
    }

    pub(crate) fn verify(&self, actor: &Public, aad: &[u8]) -> Result<()> {
        actor.verify(aad, self.raw.get().as_bytes(), &decode(&self.signature)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_signatures_are_mandatory() -> Result<()> {
        let (device, _) = Device::generate()?;
        let aad = b"test-context";
        let body = br#"{"actor":"one"}"#;
        let sig = device.sign(aad, body)?;
        let public = device.public();
        public.verify(aad, body, &sig)?;
        assert!(public.verify(aad, body, &sig[..64]).is_err());
        assert!(public.verify(aad, body, &sig[64..]).is_err());
        assert!(public.verify(aad, br#"{"actor": "one"}"#, &sig).is_err());
        for offset in [0, 64] {
            let mut altered = sig.clone();
            altered[offset] ^= 1;
            assert!(public.verify(aad, body, &altered).is_err());
        }
        Ok(())
    }

    #[test]
    fn aead_binds_each_context_field_and_rejects_corruption() -> Result<()> {
        let key = seed()?;
        let address = Address::from_root(Device::generate()?.0.public())?;
        let path = name()?;
        let parent = hash(b"parent");
        let aad = address.aad("block", &path, 2, &parent, "core")?;
        let mut wire = seal(&key, &aad, b"test data")?;
        assert_eq!(&**open(&key, &aad, &wire)?, b"test data");
        assert!(open(&seed()?, &aad, &wire).is_err());
        let mut other = address.clone();
        other.vault = name()?;
        for altered in [
            other.aad("block", &path, 2, &parent, "core")?,
            address.aad("block", &name()?, 2, &parent, "core")?,
            address.aad("trail", &path, 2, &parent, "core")?,
            address.aad("block", &path, 1, &parent, "core")?,
            address.aad("block", &path, 2, &hash(b"other"), "core")?,
            address.aad("block", &path, 2, &parent, "history")?,
        ] {
            assert!(open(&key, &altered, &wire).is_err());
        }
        wire[24] ^= 1;
        assert!(open(&key, &aad, &wire).is_err());
        Ok(())
    }

    #[test]
    fn local_passphrase_and_vault_are_bound() -> Result<()> {
        let key = seed()?;
        let pass = b"test-passphrase";
        let wrapped = lock(pass, &key, "vault")?;
        assert!(unlock(pass, &wrapped, "vault")? == key);
        assert!(unlock(b"wrong-passphrase", &wrapped, "vault").is_err());
        assert!(unlock(pass, &wrapped, "other-vault").is_err());
        Ok(())
    }

    #[test]
    fn deterministic_interop_vector() -> Result<()> {
        let secret = Zeroizing::new(std::array::from_fn(|i| i as u8));
        let actor = Device::from_seed(&secret)?;
        let addr = Address::from_root(actor.public())?;
        let aad = addr.aad("tip", &addr.tip, 7, &hash(b"prior"), &encode([3u8; 16]))?;
        let body = br#"{"height":22,"writer":"synthetic"}"#;
        let sig = actor.sign(&aad, body)?;
        let salt = [5u8; 16];
        let local = local_key(b"test-passphrase", &salt)?;
        let vector = serde_json::json!({
            "suite": SUITE, "seed":encode(secret.as_ref()),
            "address":addr, "aad":encode(aad), "body":encode(body),
            "signature":encode(sig), "argon2id":encode(local.as_ref()),
        });
        let expected: serde_json::Value = crate::parse(include_bytes!("../interop/epsilon.json"))?;
        assert_eq!(vector, expected);
        Ok(())
    }
}
