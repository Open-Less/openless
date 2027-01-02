use super::*;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header, jwk::JwkSet};
use serde::de::DeserializeOwned;
use url::Url;

#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    jwks_uri: String,
    revocation_endpoint: String,
}

#[derive(Deserialize)]
struct Claims {
    sub: String,
    nonce: String,
    email: Option<String>,
}

#[derive(Deserialize)]
struct Exchange {
    access_token: String,
    refresh_token: Option<String>,
    #[serde(default)]
    id_token: Option<String>,
    scope: Option<String>,
    token_type: String,
    expires_in: u64,
}

impl Exchange {
    fn tokens(self, old: Option<&Tokens>) -> Result<Tokens, ProviderError> {
        if !self.token_type.eq_ignore_ascii_case("bearer") || self.expires_in == 0 {
            return Err(Authentication);
        }
        sensitive(self.access_token.as_bytes())?;
        if let Some(scope) = self.scope {
            for required in ["chatgpt.tokens.use.direct", "resource.invoke"] {
                if !scope.split_ascii_whitespace().any(|s| s == required) {
                    return Err(Authentication);
                }
            }
        } else if old.is_none() {
            return Err(Authentication);
        }
        Ok(Tokens {
            access: self.access_token,
            refresh: self
                .refresh_token
                .or_else(|| old.map(|tokens| tokens.refresh.clone()))
                .filter(|v| !v.is_empty())
                .ok_or(Authentication)?,
            expires_at: now().checked_add(self.expires_in).ok_or(InvalidResponse)?,
        })
    }
}

impl Accounts {
    async fn fetch<T: DeserializeOwned>(
        &self,
        request: RequestBuilder,
    ) -> Result<T, ProviderError> {
        let response = request.send().await.map_err(network)?;
        if matches!(response.status().as_u16(), 400 | 401 | 403) {
            return Err(Authentication);
        }
        let data = Zeroizing::new(body(response).await?);
        serde_json::from_slice(&data).map_err(|_| InvalidResponse)
    }

    async fn metadata(&self) -> Result<Discovery, ProviderError> {
        let url = format!("{}/.well-known/openid-configuration", self.issuer);
        let metadata: Discovery = self.fetch(self.client.get(url)).await?;
        if metadata.issuer != self.issuer {
            return Err(Authentication);
        }
        let expected = Url::parse(&self.issuer)
            .map_err(|_| InvalidConfiguration)?
            .origin();
        for endpoint in [&metadata.jwks_uri, &metadata.revocation_endpoint] {
            let url = Url::parse(endpoint).map_err(|_| InvalidResponse)?;
            if url.origin() != expected || !url.username().is_empty() || url.password().is_some() {
                return Err(Authentication);
            }
        }
        Ok(metadata)
    }

    fn token_endpoint(&self) -> RequestBuilder {
        self.client
            .post(format!("{}/api/accounts/oauth/token", self.issuer))
    }

    pub(super) async fn exchange(
        &self,
        pending: &browser::Pending,
        code: &str,
    ) -> Result<Registration, ProviderError> {
        let token: Exchange = self
            .fetch(self.token_endpoint().form(&[
                ("grant_type", "authorization_code"),
                ("client_id", pending.client.as_str()),
                ("code", code),
                ("resource", RESOURCE),
                ("redirect_uri", &pending.callback),
                ("code_verifier", &pending.verifier),
            ]))
            .await?;
        let id = token.id_token.as_deref().ok_or(Authentication)?;
        let header = decode_header(id).map_err(|_| Authentication)?;
        if header.alg != Algorithm::RS256 {
            return Err(Authentication);
        }
        let kid = header.kid.ok_or(Authentication)?;
        let metadata = self.metadata().await?;
        let keys: JwkSet = self.fetch(self.client.get(metadata.jwks_uri)).await?;
        let key = DecodingKey::from_jwk(keys.find(&kid).ok_or(Authentication)?)
            .map_err(|_| Authentication)?;
        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_required_spec_claims(&["sub", "iss", "aud", "exp"]);
        validation.set_issuer(&[&self.issuer]);
        validation.set_audience(&[&pending.client]);
        validation.leeway = 0;
        let claims = decode::<Claims>(id, &key, &validation)
            .map_err(|_| Authentication)?
            .claims;
        if claims.nonce != pending.nonce || claims.sub.is_empty() {
            return Err(Authentication);
        }
        Ok(Registration {
            client_id: pending.client.clone(),
            subject: claims.sub,
            email: claims.email.unwrap_or_default(),
            tokens: Some(token.tokens(None)?),
        })
    }

    pub(super) async fn refresh(
        &self,
        client: &str,
        previous: &Tokens,
    ) -> Result<Tokens, ProviderError> {
        let token: Exchange = self
            .fetch(self.token_endpoint().form(&[
                ("grant_type", "refresh_token"),
                ("client_id", client),
                ("refresh_token", previous.refresh.as_str()),
                ("resource", RESOURCE),
            ]))
            .await?;
        token.tokens(Some(previous))
    }

    pub(super) async fn revoke(
        &self,
        client: &str,
        tokens: &Tokens,
    ) -> Result<bool, ProviderError> {
        let metadata = self.metadata().await?;
        for retry in [false, true] {
            let result = self
                .client
                .post(&metadata.revocation_endpoint)
                .form(&[
                    ("token", tokens.refresh.as_str()),
                    ("client_id", client),
                    ("token_type_hint", "refresh_token"),
                ])
                .send()
                .await;
            match result {
                Ok(response) if retry || !response.status().is_server_error() => {
                    return Ok(response.status().is_success());
                }
                Err(err) if retry => return Err(network(err)),
                _ => tokio::time::sleep(Duration::from_millis(300)).await,
            }
        }
        Ok(false)
    }
}
