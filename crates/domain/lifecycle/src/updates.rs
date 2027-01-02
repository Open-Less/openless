use base64::{Engine, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use openless_lifecycle_contract::{SignedUpdate, UpdateError, UpdateSource};
use openless_values::LocationId;
use percent_encoding::percent_decode_str;
use semver::Version;
use serde::Deserialize;
use url::Url;

use UpdateError::{Incompatible, InvalidSignature, RollbackRejected};

const MANIFEST_LIMIT: usize = 1024 * 1024;
const SIGNATURE_LIMIT: usize = 8192;
pub const UPDATE_ARCHIVE_LIMIT: usize = 768 * 1024 * 1024;

pub use openless_lifecycle_contract::UpdateChannel;

/// Trust inputs come from the packaged application, never the feed.
/// The signed build name can differ from the public download filename.
#[derive(Clone)]
pub struct ReleasePolicy {
    installed: Version,
    channel: UpdateChannel,
    build: String,
    key: PublicKey,
}

#[derive(Deserialize)]
struct Manifest {
    version: String,
    url: String,
    signature: String,
    notes: Option<String>,
}

/// Preflight only. An installer must verify the actual immutable artifact before use.
pub struct Release {
    version: String,
    url: Url,
    notes: String,
    signature: Vec<u8>,
}

impl Release {
    pub fn version(&self) -> &str {
        &self.version
    }
    pub fn url(&self) -> &str {
        self.url.as_str()
    }
    pub fn notes(&self) -> &str {
        &self.notes
    }

    /// SignedUpdate carries the decoded Minisign text, including its trusted comment.
    pub fn bind(self, artifact: LocationId) -> SignedUpdate {
        SignedUpdate {
            version: self.version,
            signature: self.signature,
            artifact,
        }
    }
}

impl ReleasePolicy {
    pub fn new(
        installed: &str,
        channel: UpdateChannel,
        build: &str,
        public_key: &str,
    ) -> Result<Self, UpdateError> {
        if build.trim().is_empty() || build.contains(['/', '\\', '\t', '\n', '\r']) {
            return Err(Incompatible);
        }
        let bytes = decode(public_key)?;
        let key = PublicKey::decode(std::str::from_utf8(&bytes).map_err(|_| InvalidSignature)?)
            .map_err(|_| InvalidSignature)?;
        Ok(Self {
            installed: Version::parse(installed).map_err(|_| Incompatible)?,
            channel,
            build: build.into(),
            key,
        })
    }

    /// The selected manifest may change. The installed version, artifact
    /// identity and trust anchor remain those of the running build.
    pub fn for_channel(&self, channel: UpdateChannel) -> Self {
        Self {
            channel,
            ..self.clone()
        }
    }

    pub fn parse(&self, bytes: &[u8]) -> Result<Option<Release>, UpdateError> {
        if bytes.len() > MANIFEST_LIMIT {
            return Err(Incompatible);
        }
        let manifest: Manifest = serde_json::from_slice(bytes).map_err(|_| Incompatible)?;
        if !self.newer(&manifest.version)? {
            return Ok(None);
        }
        let url = download_url(&manifest.url)?;
        let signature = decode(&manifest.signature)?;
        self.signature(&manifest.version, &signature)?;
        Ok(Some(Release {
            version: manifest.version,
            url,
            notes: manifest
                .notes
                .unwrap_or_default()
                .chars()
                .take(3200)
                .collect(),
            signature,
        }))
    }

    /// Also apply the local policy when the source returns a cached release.
    pub async fn latest(
        &self,
        source: &dyn UpdateSource,
    ) -> Result<Option<SignedUpdate>, UpdateError> {
        let Some(update) = source.latest(self.channel).await? else {
            return Ok(None);
        };
        if !self.newer(&update.version)? {
            return Ok(None);
        }
        self.signature(&update.version, &update.signature)?;
        Ok(Some(update))
    }

    /// The host supplies consecutive chunks from the same immutable object it installs.
    pub fn verify<'a>(
        &self,
        update: &SignedUpdate,
        chunks: impl IntoIterator<Item = &'a [u8]>,
    ) -> Result<(), UpdateError> {
        self.verify_chunks(update, chunks.into_iter().map(Ok))
    }

    /// Propagate a failed read even when the preceding bytes form a valid signature.
    pub fn verify_chunks<B: AsRef<[u8]>>(
        &self,
        update: &SignedUpdate,
        chunks: impl IntoIterator<Item = Result<B, UpdateError>>,
    ) -> Result<(), UpdateError> {
        if !self.newer(&update.version)? {
            return Err(RollbackRejected);
        }
        let signature = self.signature(&update.version, &update.signature)?;
        let mut verifier = self
            .key
            .verify_stream(&signature)
            .map_err(|_| InvalidSignature)?;
        let mut available = UPDATE_ARCHIVE_LIMIT;
        for chunk in chunks {
            let bytes = chunk?;
            let chunk = bytes.as_ref();
            available = available.checked_sub(chunk.len()).ok_or(Incompatible)?;
            verifier.update(chunk);
        }
        if available == UPDATE_ARCHIVE_LIMIT {
            return Err(InvalidSignature);
        }
        verifier.finalize().map_err(|_| InvalidSignature)
    }

    fn newer(&self, text: &str) -> Result<bool, UpdateError> {
        let version = Version::parse(text).map_err(|_| Incompatible)?;
        let valid = match self.channel {
            UpdateChannel::Stable => version.pre.is_empty(),
            UpdateChannel::Beta => version
                .pre
                .as_str()
                .get(..5)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("beta.")),
        };
        if !valid {
            return Err(Incompatible);
        }
        Ok(version.cmp_precedence(&self.installed).is_gt())
    }

    fn signature(&self, version: &str, bytes: &[u8]) -> Result<Signature, UpdateError> {
        if bytes.len() > SIGNATURE_LIMIT {
            return Err(InvalidSignature);
        }
        let text = std::str::from_utf8(bytes).map_err(|_| InvalidSignature)?;
        let signature = Signature::decode(text).map_err(|_| InvalidSignature)?;
        let comment = signature.trusted_comment();
        for (prefix, expected) in [("version:", version), ("file:", self.build.as_str())] {
            let mut values = comment
                .split('\t')
                .filter_map(|field| field.strip_prefix(prefix));
            if values.next() != Some(expected) || values.next().is_some() {
                return Err(InvalidSignature);
            }
        }
        Ok(signature)
    }
}

fn decode(text: &str) -> Result<Vec<u8>, UpdateError> {
    if text.len() > SIGNATURE_LIMIT {
        return Err(InvalidSignature);
    }
    STANDARD.decode(text.trim()).map_err(|_| InvalidSignature)
}

fn download_url(raw: &str) -> Result<Url, UpdateError> {
    let url = Url::parse(raw).map_err(|_| Incompatible)?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(Incompatible);
    }
    let prefix = match url.host_str() {
        Some("github.com") => "/Open-Less/openless/releases/download/",
        Some("dl.aeoform.com") => "/releases/",
        _ => return Err(Incompatible),
    };
    let mut segments = url
        .path()
        .strip_prefix(prefix)
        .ok_or(Incompatible)?
        .split('/');
    for _ in 0..2 {
        let segment = percent_decode_str(segments.next().ok_or(Incompatible)?)
            .decode_utf8()
            .map_err(|_| Incompatible)?;
        if segment.is_empty() || segment.contains("..") || segment.contains(['/', '\\', '\0']) {
            return Err(Incompatible);
        }
    }
    if segments.next().is_some() {
        return Err(Incompatible);
    }
    Ok(url)
}
