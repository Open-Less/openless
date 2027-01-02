use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use hmac::{Hmac, Mac};
use md5::{Digest, Md5};
use openless_credentials_contract::ProtectedInput;
use serde_json::{Value, json};
use sha1::Sha1;
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;
use zeroize::Zeroizing;

fn token(value: &ProtectedInput) -> Result<&str, ProviderError> {
    sensitive(&value.0)?;
    std::str::from_utf8(&value.0).map_err(|_| Authentication)
}

impl Cloud {
    /// Encode the same secure item format used by migration. Never expose its contents
    /// as part of a channel configuration or put the private signing key in a URL.
    pub fn credentials(secret: ProviderSecret) -> Result<ProtectedInput, ProviderError> {
        let value = match secret {
            ProviderSecret::ApiKey(input) => {
                if input.0.trim_ascii_start().starts_with(b"{") {
                    private_headers(&input.0)?;
                } else {
                    token(&input)?;
                }
                return Ok(input);
            }
            ProviderSecret::Volcengine {
                app_key,
                access_key,
                resource_id,
            } => {
                if let Some(id) = &resource_id {
                    sensitive(id.as_bytes())?;
                }
                json!({"appKey":token(&app_key)?,"accessKey":token(&access_key)?,"resourceId":resource_id})
            }
            ProviderSecret::TencentCloud {
                app_id,
                secret_id,
                secret_key,
            } => {
                identifier(&app_id)?;
                json!({"tencentCloudAppId":app_id,"tencentCloudSecretId":token(&secret_id)?,"tencentCloudSecretKey":token(&secret_key)?})
            }
            ProviderSecret::Xfyun { app_id, api_key } => {
                identifier(&app_id)?;
                json!({"xfyunAppId":app_id,"xfyunApiKey":token(&api_key)?})
            }
        };
        Ok(ProtectedInput(
            serde_json::to_vec(&value)
                .map_err(|_| InvalidConfiguration)?
                .into(),
        ))
    }
}

pub(super) enum Identity {
    Xfyun {
        app: String,
        key: Zeroizing<String>,
    },
    Tencent {
        app: String,
        id: String,
        key: Zeroizing<String>,
    },
}

fn identifier(input: &str) -> Result<String, ProviderError> {
    if input.is_empty()
        || !input
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        return Err(Authentication);
    }
    Ok(input.to_owned())
}

// These algorithms are required by the two legacy vendor wire protocols.
fn signature(secret: &str, payload: &str) -> Result<String, ProviderError> {
    let mut mac = Hmac::<Sha1>::new_from_slice(secret.as_bytes()).map_err(|_| Authentication)?;
    mac.update(payload.as_bytes());
    Ok(STANDARD.encode(mac.finalize().into_bytes()))
}

impl Identity {
    pub(super) fn parse(service: &str, bytes: &[u8]) -> Result<Self, ProviderError> {
        let data: Value = serde_json::from_slice(bytes).map_err(|_| Authentication)?;
        let field = |key: &str| {
            data[key]
                .as_str()
                .filter(|v| !v.is_empty())
                .ok_or(Authentication)
        };
        if service == "tencent-cloud" {
            Ok(Self::Tencent {
                app: identifier(field("tencentCloudAppId")?)?,
                id: identifier(field("tencentCloudSecretId")?)?,
                key: Zeroizing::new(field("tencentCloudSecretKey")?.to_owned()),
            })
        } else {
            Ok(Self::Xfyun {
                app: identifier(field("xfyunAppId")?)?,
                key: Zeroizing::new(field("xfyunApiKey")?.to_owned()),
            })
        }
    }

    pub(super) fn signed(&self, mut url: Url, model: &str) -> Result<Url, ProviderError> {
        let epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| ServiceUnavailable)?
            .as_secs();
        let now = epoch.to_string();
        match self {
            Self::Xfyun { app, key } => {
                let digest = Md5::digest(format!("{app}{now}").as_bytes());
                let sign = signature(key, &format!("{digest:x}"))?;
                url.query_pairs_mut().extend_pairs([
                    ("appid", app.as_str()),
                    ("ts", now.as_str()),
                    ("signa", sign.as_str()),
                    ("lang", "cn"),
                ]);
            }
            Self::Tencent { app, id, key } => {
                if model.is_empty()
                    || !model
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                {
                    return Err(InvalidConfiguration);
                }
                url.path_segments_mut()
                    .map_err(|_| InvalidConfiguration)?
                    .push(app);
                let voice = uuid::Uuid::new_v4().to_string();
                let nonce = getrandom::u32()
                    .map_err(|_| ServiceUnavailable)?
                    .to_string();
                let expiry = (epoch + 3600).to_string();
                // Tencent signs the lexicographically ordered, unescaped request parameters.
                url.query_pairs_mut().extend_pairs([
                    ("engine_model_type", model),
                    ("expired", &expiry),
                    ("filter_dirty", "0"),
                    ("filter_empty_result", "1"),
                    ("filter_modal", "1"),
                    ("filter_punc", "0"),
                    ("needvad", "1"),
                    ("nonce", &nonce),
                    ("secretid", id),
                    ("timestamp", &now),
                    ("voice_format", "1"),
                    ("voice_id", &voice),
                ]);
                let canonical = &url[url::Position::BeforeHost..];
                let sign = signature(key, canonical)?;
                url.query_pairs_mut().append_pair("signature", &sign);
            }
        }
        Ok(url)
    }
}

/// Header-based realtime authentication is one protected credential. Transport
/// headers and WebSocket negotiation are reserved for the protocol implementation.
pub(super) fn private_headers(raw: &[u8]) -> Result<reqwest::header::HeaderMap, ProviderError> {
    if raw.len() > 65536 {
        return Err(InvalidConfiguration);
    }
    let values: std::collections::BTreeMap<String, String> =
        serde_json::from_slice(raw).map_err(|_| Authentication)?;
    if values.is_empty() || values.len() > 64 {
        return Err(Authentication);
    }
    let mut headers = reqwest::header::HeaderMap::new();
    for (name, value) in values {
        let name = reqwest::header::HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| InvalidConfiguration)?;
        if !matches!(name.as_str(), "authorization" | "api-key" | "x-api-key")
            && !name.as_str().starts_with("x-")
            || name.as_str().starts_with("x-forwarded-")
            || value.trim().is_empty()
        {
            return Err(InvalidConfiguration);
        }
        let mut header = HeaderValue::from_str(&value).map_err(|_| Authentication)?;
        header.set_sensitive(true);
        if headers.insert(name, header).is_some() {
            return Err(InvalidConfiguration);
        }
    }
    Ok(headers)
}
