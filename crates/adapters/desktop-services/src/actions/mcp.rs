use super::{Actions, LIMIT};
use openless_assist_contract::{AssistError, McpHealth, ServerHealth};
use openless_values::BoxFuture;
use reqwest::{
    Client, Url,
    header::{ACCEPT, HeaderValue},
};
use serde_json::{Value, json};
use std::time::Duration;

// Streamable HTTP revisions, in order of preference.
const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];

pub(super) struct Mcp {
    protocol: Option<&'static str>,
    url: Url,
    client: Client,
    session: Option<HeaderValue>,
}

impl Mcp {
    pub(super) async fn connect(server: &str) -> Result<Self, ServerHealth> {
        use ServerHealth::Unreachable;
        let url = Url::parse(server).map_err(|_| Unreachable)?;
        let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
            || !(url.scheme() == "https" || (url.scheme() == "http" && local))
        {
            return Err(Unreachable);
        }
        let mut client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(12));
        if local {
            client = client.no_proxy();
        }
        let client = client.build().map_err(|_| Unreachable)?;
        let mut mcp = Self {
            url,
            client,
            protocol: None,
            session: None,
        };
        let initialized = mcp
            .call(
                Some(1),
                "initialize",
                json!({
                    "protocolVersion":VERSIONS[0],"capabilities":{},
                    "clientInfo":{"name":"OpenLess","version":env!("CARGO_PKG_VERSION")}
                }),
            )
            .await?;
        mcp.protocol = Some(
            VERSIONS
                .iter()
                .copied()
                .find(|version| initialized["protocolVersion"] == *version)
                .ok_or(Unreachable)?,
        );
        mcp.call(None, "notifications/initialized", json!({}))
            .await?;
        Ok(mcp)
    }

    pub(super) async fn call(
        &mut self,
        id: Option<u64>,
        method: &str,
        params: Value,
    ) -> Result<Value, ServerHealth> {
        use ServerHealth::*;
        let mut body = json!({"jsonrpc":"2.0","method":method,"params":params});
        if let Some(id) = id {
            body["id"] = id.into();
        }
        let mut req = self
            .client
            .post(self.url.clone())
            .header(ACCEPT, "application/json, text/event-stream")
            .json(&body);
        if let Some(version) = self.protocol {
            req = req.header("MCP-Protocol-Version", version);
        }
        if let Some(session) = &self.session {
            req = req.header("Mcp-Session-Id", session);
        }
        let mut response = req.send().await.map_err(|_| Unreachable)?;
        match response.status().as_u16() {
            401 | 403 => return Err(AuthenticationRequired),
            200 | 202 if id.is_none() => return Ok(Value::Null),
            200 => {}
            _ => return Err(Unreachable),
        }
        if method == "initialize" {
            self.session = response.headers().get("Mcp-Session-Id").cloned();
        }
        let sse = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("text/event-stream"));
        let mut data = Vec::new();
        let mut events = EventStream::default();
        let mut remaining = LIMIT;
        let decode = |data: &[u8]| {
            let item: Value = serde_json::from_slice(data).ok()?;
            (item["jsonrpc"] == "2.0" && item["id"].as_u64() == id)
                .then(|| item.get("result").cloned().ok_or(ToolUnavailable))
        };
        while let Some(chunk) = response.chunk().await.map_err(|_| Unreachable)? {
            remaining = remaining.checked_sub(chunk.len()).ok_or(Unreachable)?;
            if sse {
                for byte in chunk {
                    if let Some(result) = events.push(byte).as_deref().and_then(decode) {
                        return result;
                    }
                }
            } else {
                data.extend_from_slice(&chunk);
            }
        }
        decode(&data).unwrap_or(Err(Unreachable))
    }

    pub(super) async fn tool(&mut self, tool: &str) -> Result<(), ServerHealth> {
        let list = self.call(Some(2), "tools/list", json!({})).await?;
        list["tools"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item["name"] == tool))
            .then_some(())
            .ok_or(ServerHealth::ToolUnavailable)
    }
}

impl McpHealth for Actions {
    fn check(
        &self,
        server: String,
        tool: String,
    ) -> BoxFuture<'_, Result<ServerHealth, AssistError>> {
        Box::pin(async move {
            let mut mcp = match Mcp::connect(&server).await {
                Ok(mcp) => mcp,
                Err(health) => return Ok(health),
            };
            Ok(mcp.tool(&tool).await.err().unwrap_or(ServerHealth::Ready))
        })
    }
}

#[derive(Default)]
struct EventStream {
    line: Vec<u8>,
    data: Vec<u8>,
    after_cr: bool,
}

impl EventStream {
    // The line and event can both span arbitrary HTTP chunk boundaries.
    fn push(&mut self, byte: u8) -> Option<Vec<u8>> {
        let after_cr = std::mem::replace(&mut self.after_cr, byte == b'\r');
        match byte {
            b'\n' if after_cr => return None,
            b'\r' | b'\n' => {}
            _ => {
                self.line.push(byte);
                return None;
            }
        }
        if self.line.is_empty() {
            self.data.pop()?;
            return Some(std::mem::take(&mut self.data));
        }
        if let Some(value) = self.line.strip_prefix(b"data:") {
            self.data
                .extend_from_slice(value.strip_prefix(b" ").unwrap_or(value));
            self.data.push(b'\n');
        }
        self.line.clear();
        None
    }
}
