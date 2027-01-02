use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::{Instant, timeout, timeout_at},
};
use url::Url;

const START: &str = "dynamic_agent_client";
const PATH: &str = "/auth/callback";
const SCOPE: &str = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";

fn random() -> Result<String, ProviderError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| ServiceUnavailable)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub(super) struct Pending {
    listener: TcpListener,
    expiry: Instant,
    state: String,
    pub nonce: String,
    pub verifier: Zeroizing<String>,
    pub callback: String,
    pub client: String,
}

impl Pending {
    pub async fn start(
        issuer: &str,
        host: &str,
        registration: Option<&Registration>,
    ) -> Result<(Self, String), ProviderError> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|_| ServiceUnavailable)?;
        let callback = format!(
            "http://{}{PATH}",
            listener.local_addr().map_err(|_| ServiceUnavailable)?
        );
        let verifier = Zeroizing::new(random()?);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let state = random()?;
        let nonce = random()?;
        let client = registration.map_or(START, |old| &old.client_id).to_owned();
        let mut url = Url::parse(&format!("{issuer}/api/accounts/authorize"))
            .map_err(|_| InvalidConfiguration)?;
        url.query_pairs_mut().extend_pairs([
            ("client_id", client.as_str()),
            ("response_type", "code"),
            ("scope", SCOPE),
            ("resource", RESOURCE),
            ("ext_agent_host_id", host),
            ("state", &state),
            ("nonce", &nonce),
            ("redirect_uri", &callback),
            ("code_challenge_method", "S256"),
            ("code_challenge", &challenge),
        ]);
        if registration.is_none() {
            url.query_pairs_mut()
                .append_pair("agent_name_hint", "OpenLess");
        }
        let pending = Self {
            listener,
            expiry: Instant::now() + Duration::from_secs(600),
            callback,
            client,
            verifier,
            nonce,
            state,
        };
        Ok((pending, url.into()))
    }

    pub async fn accept(&mut self) -> Result<Zeroizing<String>, ProviderError> {
        let (mut socket, peer) = timeout_at(self.expiry, self.listener.accept())
            .await
            .map_err(|_| Timeout)?
            .map_err(|_| ServiceUnavailable)?;
        if !peer.ip().is_loopback() {
            return Err(Authentication);
        }
        let result = timeout(Duration::from_secs(5), self.read(&mut socket))
            .await
            .map_err(|_| Timeout)?;
        let status = if result.is_ok() {
            "200 OK"
        } else {
            "400 Bad Request"
        };
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Length: 0\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n"
        );
        let _ = socket.write_all(response.as_bytes()).await;
        result
    }

    async fn read(&mut self, stream: &mut TcpStream) -> Result<Zeroizing<String>, ProviderError> {
        let mut bytes = Zeroizing::new(vec![0u8; 16 * 1024]);
        let mut offset = 0;
        loop {
            let n = stream
                .read(&mut bytes[offset..])
                .await
                .map_err(|_| Authentication)?;
            if n == 0 {
                return Err(Authentication);
            }
            offset += n;
            if bytes[..offset].windows(4).any(|v| v == b"\r\n\r\n") {
                break;
            }
        }
        let request = std::str::from_utf8(&bytes[..offset]).map_err(|_| Authentication)?;
        let mut lines = request.lines();
        let mut start = lines.next().ok_or(Authentication)?.split_ascii_whitespace();
        if start.next() != Some("GET") {
            return Err(Authentication);
        }
        let (path, query) = start
            .next()
            .and_then(|s| s.split_once('?'))
            .ok_or(Authentication)?;
        let mut hosts = lines
            .take_while(|l| !l.is_empty())
            .filter_map(|l| l.split_once(':'))
            .filter(|(name, _)| name.eq_ignore_ascii_case("host"));
        let host = hosts.next().ok_or(Authentication)?.1.trim();
        if path != PATH || hosts.next().is_some() || format!("http://{host}{path}") != self.callback
        {
            return Err(Authentication);
        }
        let mut values = HashMap::new();
        for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
            if values.insert(key, value).is_some() {
                return Err(Authentication);
            }
        }
        if values.get("state").is_none_or(|v| v != &self.state) || values.contains_key("error") {
            return Err(Authentication);
        }
        if let Some(issued) = values.get("client_id") {
            if issued.is_empty()
                || issued == START
                || (self.client != START && *issued != self.client)
            {
                return Err(Authentication);
            }
            self.client = issued.to_string();
        }
        if self.client == START {
            return Err(Authentication);
        }
        Ok(Zeroizing::new(
            values
                .remove("code")
                .filter(|v| !v.is_empty())
                .ok_or(Authentication)?
                .into_owned(),
        ))
    }
}
